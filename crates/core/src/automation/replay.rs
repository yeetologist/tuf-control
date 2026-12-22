use super::{
    Action, Applications, Decision, Evidence, PolicyStore, PowerSource, Restrictions, Rule,
    Session, Simulation,
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    version: u8,
    automatic: Option<bool>,
    rules: Option<Vec<Rule>>,
    events: Vec<Event>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    at_ms: u64,
    #[serde(default)]
    wake: bool,
    source: PowerSource,
    battery_percent: Option<u8>,
    windows: Option<Windows>,
    change: Option<Action>,
    command: Option<Command>,
    #[serde(default)]
    restrictions: Restrictions,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Windows {
    running: Vec<String>,
    focused: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Command {
    Start(String),
    Exited,
    Failed,
}

#[derive(Serialize)]
pub struct Step {
    pub result: Simulation,
    pub paused: bool,
    pub wake: bool,
    pub command: Option<String>,
    pub command_event: Option<&'static str>,
}

impl Replay {
    #[doc = include_str!("../../docs/replay.md")]
    pub fn resolve(self, mut store: PolicyStore) -> Result<Vec<Step>, String> {
        if self.version != 1 || !(1..=128).contains(&self.events.len()) || !store.valid() {
            return Err("expected a valid policy and 1–128 version 1 replay events".into());
        }
        if let Some(rules) = self.rules {
            store.rules = rules;
        }
        if let Some(enabled) = self.automatic {
            store.permissions.automatic_switching = enabled;
        }
        let mut session = Session::default();
        let mut command = None;
        let mut previous = 0;
        let mut steps = Vec::with_capacity(self.events.len());
        for (i, event) in self.events.into_iter().enumerate() {
            if event.at_ms < previous {
                return Err(format!("event {}: time moved backwards", i + 1));
            }
            previous = event.at_ms;
            let step = event
                .resolve(&store, &mut session, &mut command)
                .map_err(|e| format!("event {}: {e}", i + 1))?;
            steps.push(step);
        }
        Ok(steps)
    }
}

impl Event {
    fn resolve(
        self,
        store: &PolicyStore,
        session: &mut Session,
        command: &mut Option<String>,
    ) -> Result<Step, String> {
        if self.wake {
            session.wake(self.at_ms);
        }
        session.observe(Some(self.source), self.at_ms);
        if let Some(action) = self.change {
            if self.command.is_some() {
                return Err("use separate events for changes and commands".into());
            }
            session.update(&action, store, self.source, self.at_ms)?;
        }
        let starting = matches!(self.command, Some(Command::Start(_)));
        let command_event = match self.command {
            Some(Command::Start(id)) if command.is_none() => {
                *command = Some(id);
                Some("start")
            }
            Some(exit @ (Command::Exited | Command::Failed)) if command.is_some() => {
                *command = None;
                Some(if matches!(exit, Command::Failed) {
                    "failed"
                } else {
                    "exited"
                })
            }
            Some(_) => return Err("invalid command transition".into()),
            None => None,
        };
        let apps = self.windows.map(|w| Applications {
            revision: store.revision,
            running: w.running,
            focused: w.focused,
        });
        let result = session.explain(
            store,
            self.source,
            self.at_ms,
            self.battery_percent,
            self.restrictions,
            Evidence {
                applications: apps.as_ref(),
                command: command.as_deref(),
            },
        )?;
        if starting && !matches!(result.decision, Decision::Command { .. }) {
            return Err("command blocked by recovery, exclusive session or override".into());
        }
        Ok(Step {
            result,
            paused: session.paused(),
            wake: self.wake,
            command: command.clone(),
            command_event,
        })
    }
}
