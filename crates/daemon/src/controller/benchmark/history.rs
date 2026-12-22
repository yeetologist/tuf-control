use super::{Conditions, Controller, Paths, Window};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Error, ErrorKind, Result},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tuf_core::{
    benchmark::{BASELINE_BATCHES, BASELINE_FIXTURE, DisplayContext, MAX_RUN_MS},
    graphics::Mode,
    policy::PlatformProfile,
};

const LIMIT: usize = 16;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    sequence: u64,
    unix_seconds: u64,
    platform: PlatformProfile,
    boost: bool,
    routing: Option<Mode>,
    min_mc: u32,
    window_peak_mc: u32,
    supervision: Supervision,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state", deny_unknown_fields)]
enum Supervision {
    Unfinished,
    Stopped {
        reason: Stop,
    },
    Rechecked {
        elapsed_ms: u64,
        start_mc: u32,
        peak_mc: u32,
        package_mj: Option<u32>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stop {
    ClientDisconnected,
    Deadline,
    InvalidAcknowledgement,
    ConditionsOrIo,
}

impl Supervision {
    fn stopped(error: &Error) -> Self {
        let reason = match error.kind() {
            ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof => {
                Stop::ClientDisconnected
            }
            ErrorKind::TimedOut | ErrorKind::WouldBlock => Stop::Deadline,
            ErrorKind::InvalidData
                if error.to_string() == "invalid CPU baseline acknowledgement" =>
            {
                Stop::InvalidAcknowledgement
            }
            _ => Stop::ConditionsOrIo,
        };
        Self::Stopped { reason }
    }
}

impl Entry {
    fn valid(&self) -> bool {
        self.sequence > 0
            && self.min_mc > 0
            && self.window_peak_mc < 92_000
            && self
                .window_peak_mc
                .checked_sub(self.min_mc)
                .is_some_and(|n| n <= 3000)
            && matches!(self.routing, None | Some(Mode::Hybrid | Mode::AsusMuxDgpu))
            && match self.supervision {
                Supervision::Rechecked {
                    elapsed_ms,
                    start_mc,
                    peak_mc,
                    package_mj,
                } => {
                    (1..=MAX_RUN_MS).contains(&elapsed_ms)
                        && (1..=peak_mc).contains(&start_mc)
                        && peak_mc < 92_000
                        && package_mj != Some(0)
                }
                Supervision::Stopped { .. } | Supervision::Unfinished => true,
            }
    }
}

pub(super) struct History {
    file: PathBuf,
    entries: Vec<Entry>,
}

impl History {
    fn load(file: PathBuf) -> Result<Self> {
        let entries: Vec<Entry> = match fs::symlink_metadata(&file) {
            Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
            Ok(meta) if meta.is_file() && meta.len() <= 32_768 => {
                serde_json::from_slice(&fs::read(&file)?)?
            }
            _ => return Err(Error::other("CPU baseline history unavailable")),
        };
        if entries.len() > LIMIT
            || !entries.iter().all(Entry::valid)
            || !entries
                .windows(2)
                .all(|p| p[0].sequence.checked_add(1) == Some(p[1].sequence))
        {
            return Err(Error::other("invalid CPU baseline history"));
        }
        Ok(Self { file, entries })
    }

    fn save(&self) -> Result<()> {
        let path = self
            .file
            .to_str()
            .ok_or_else(|| Error::other("invalid history path"))?;
        crate::write(path, &serde_json::to_vec(&self.entries)?)
    }

    fn push(&mut self, mut entry: Entry) -> Result<()> {
        entry.sequence = self
            .entries
            .last()
            .map_or(0, |last| last.sequence)
            .checked_add(1)
            .ok_or_else(|| Error::other("CPU baseline sequence exhausted"))?;
        if self.entries.len() == LIMIT {
            self.entries.remove(0);
        }
        self.entries.push(entry);
        self.save()
    }

    pub(super) fn begin(
        paths: &Paths,
        baseline: &Conditions,
        window: &Window,
        display: Option<&DisplayContext>,
    ) -> Result<Self> {
        let mut history = Self::load(file(&paths.journal))?;
        history.push(Entry {
            sequence: 0,
            unix_seconds: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(Error::other)?
                .as_secs(),
            platform: baseline.cooling.profile,
            boost: baseline.frequency.boost,
            routing: display.and_then(DisplayContext::routing),
            min_mc: window.min_mc,
            window_peak_mc: window.peak_mc,
            supervision: Supervision::Unfinished,
        })?;
        Ok(history)
    }

    pub(super) fn finish(mut self, result: Result<Value>) -> Result<Value> {
        let last = self
            .entries
            .last_mut()
            .ok_or_else(|| Error::other("missing baseline attempt"))?;
        let sequence = last.sequence;
        last.supervision = match &result {
            Ok(receipt) => Supervision::Rechecked {
                elapsed_ms: serde_json::from_value(receipt["elapsed_ms"].clone())?,
                start_mc: serde_json::from_value(receipt["start_mc"].clone())?,
                peak_mc: serde_json::from_value(receipt["peak_mc"].clone())?,
                package_mj: serde_json::from_value(receipt["package_mj"].clone())?,
            },
            Err(e) => Supervision::stopped(e),
        };
        if !last.valid() {
            return Err(Error::other("invalid baseline summary"));
        }
        if let Err(error) = self.save() {
            return Err(Error::other(match result {
                Ok(_) => format!("baseline history not confirmed: {error}"),
                Err(e) => format!("{e}; baseline history not confirmed: {error}"),
            }));
        }
        let mut receipt = result?;
        receipt["sequence"] = json!(sequence);
        Ok(receipt)
    }
}

fn file(journal: &Path) -> PathBuf {
    journal.with_file_name("cpu-baselines-v1.json")
}

impl Controller {
    pub(in crate::controller) fn benchmark_history(&self) -> Result<Value> {
        if self.mode != "managed" || self.paths.ryzen.is_none() || !self.paths.cooling {
            return Err(Error::other("requires Managed with CPU control enabled"));
        }
        let _writer = self
            .writer
            .try_lock()
            .map_err(|_| Error::other("controller busy"))?;
        let mut history = History::load(file(&self.paths.journal))?;
        history.entries.reverse();
        Ok(
            json!({"kind":"cpu_benchmark_history","version":1,"fixture":BASELINE_FIXTURE,
            "threads":1,"batches":BASELINE_BATCHES,"source":"ac","applied":false,
            "client_correctness_verified":false,"entries":history.entries}),
        )
    }
}

#[test]
fn retain_the_last_sixteen_attempts_and_preserve_unfinished_on_write_failure() -> Result<()> {
    let path = std::env::temp_dir().join(format!("bench-history-{}", std::process::id()));
    fs::create_dir(&path)?;
    let file = path.join("log");
    let mut h = History::load(file.clone())?;
    for n in 1..=20 {
        h.push(Entry {
            sequence: 0,
            unix_seconds: n,
            platform: PlatformProfile::Quiet,
            boost: false,
            routing: None,
            min_mc: 41000,
            window_peak_mc: 42000,
            supervision: Supervision::Unfinished,
        })?;
    }
    let saved = History::load(file.clone())?;
    assert_eq!(saved.entries.len(), LIMIT);
    assert_eq!(saved.entries[0].sequence, 5);
    assert_eq!(saved.entries[15].sequence, 20);
    let before = fs::read(&file)?;
    fs::create_dir(path.join("log.new"))?;
    let error = saved
        .finish(Err(Error::other("original failure")))
        .unwrap_err();
    assert!(error.to_string().contains("original failure"));
    assert!(error.to_string().contains("history not confirmed"));
    assert_eq!(fs::read(&file)?, before);
    fs::remove_dir_all(path)
}
