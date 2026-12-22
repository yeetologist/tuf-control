use super::{Connection, Controller, Error, Paths, Record, Result, Stage, Value, system};
use serde::{Deserialize, Serialize};
use tuf_core::render::{Render, Sample};
use tuf_hardware::{cooling, cpu};
use tuf_protocol::now_ms;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Session {
    pub(super) ticket: String,
    pub(super) data: Render,
}
impl Session {
    pub(super) fn new() -> Result<Self> {
        let ticket = std::fs::read_to_string("/proc/sys/kernel/random/uuid")?
            .trim()
            .to_owned();
        system::unit(&ticket)?;
        Ok(Self {
            ticket,
            data: Render::default(),
        })
    }
    pub(super) fn valid(&self) -> bool {
        system::unit(&self.ticket).is_ok() && self.data.valid()
    }
}
impl Record {
    fn render_sample(&self, paths: &Paths) -> Result<Sample> {
        let [Some(cpu), Some(gpu)] = cooling::rpm(&paths.sys) else {
            return Err(Error::other("missing fan feedback"));
        };
        let sample = Sample {
            at_ms: now_ms(),
            gpu: self
                .observed
                .ok_or_else(|| Error::other("missing GPU observation"))?,
            tctl_mc: cpu::tctl(&paths.sys)?,
            rpm: [cpu, gpu],
        };
        if !sample.safe() {
            return Err(Error::other("render safety check failed or boost lost"));
        }
        Ok(sample)
    }
    pub(super) fn arm_render(&mut self, paths: &Paths) -> Result<()> {
        if self.render.is_none() {
            return Ok(());
        }
        let sample = self.render_sample(paths)?;
        if !sample.ready() || self.deadline.saturating_sub((paths.now)()) < 11 {
            return Err(Error::other(
                "insufficient thermal or time headroom for rendering",
            ));
        }
        if let Some(session) = &mut self.render {
            session.data.samples.push(sample);
        }
        Ok(())
    }
    fn pulse(&mut self, paths: &Paths, c: &Connection, finish: bool) -> Result<()> {
        if !self.render.as_ref().is_some_and(|s| s.data.live(now_ms())) {
            return Err(Error::other("render lease expired"));
        }
        self.monitor(paths, c)?;
        let sample = self.render_sample(paths)?;
        let s = &mut self
            .render
            .as_mut()
            .ok_or_else(|| Error::other("no render session"))?
            .data;
        if !s.renew(sample) {
            return Err(Error::other("render lease expired"));
        }
        if finish && !s.loaded() {
            return Err(Error::other("GPU load not verified"));
        }
        s.client_completed = finish;
        self.save(paths)
    }
}
impl Controller {
    pub(super) fn render_pulse(&self, c: &Connection, ticket: &str, finish: bool) -> Result<Value> {
        let mut r = self
            .paths
            .trial_record()?
            .filter(|r| {
                r.stage == Stage::Running && r.render.as_ref().is_some_and(|s| s.ticket == ticket)
            })
            .ok_or_else(|| Error::other("no matching render lease"))?;
        if self.paths.renderer.is_none()
            || self
                .powerd_lease
                .lock()
                .map_err(|_| Error::other("lease unavailable"))?
                .is_none()
        {
            return Err(Error::other("render lease interrupted"));
        }
        if let Err(e) = r.pulse(&self.paths, c, finish) {
            if let Err(cleanup) = self.restore_trial(&mut r, c, e.to_string()) {
                return Err(Error::other(format!("{e}; cleanup failed: {cleanup}")));
            }
            return Err(Error::other(format!("{e}; baseline restored")));
        }
        if finish {
            self.restore_trial(&mut r, c, "render client reported completion".into())
        } else {
            Ok(r.result((self.paths.now)()))
        }
    }
}
