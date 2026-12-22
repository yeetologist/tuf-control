use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Error, ErrorKind, Read, Result},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};
use tuf_core::automation::Applications;
use tuf_protocol::session::send;

#[derive(Default)]
struct Windows {
    apps: BTreeMap<u64, Option<String>>,
    focus: Option<u64>,
}

impl Windows {
    fn update(&mut self, window: &Value, ids: &BTreeSet<String>, initial: bool) -> Option<()> {
        let id = window.get("id")?.as_u64()?;
        let app = match window.get("app_id")? {
            Value::Null => None,
            value => ids.get(value.as_str()?).cloned(),
        };
        if self.apps.insert(id, app).is_some() && initial {
            return None;
        }
        if self.apps.len() > 4096 {
            return None;
        }
        if window.get("is_focused")?.as_bool()? {
            if self.focus.is_some() && initial {
                return None;
            }
            self.focus = Some(id);
        } else if self.focus == Some(id) {
            self.focus = None;
        }
        Some(())
    }

    fn snapshot(data: &Value, ids: &BTreeSet<String>) -> Option<Self> {
        let mut state = Self::default();
        for window in data.get("windows")?.as_array()? {
            state.update(window, ids, true)?;
        }
        Some(state)
    }

    fn apply(&mut self, event: &Value, ids: &BTreeSet<String>) -> Option<()> {
        let (name, data) = variant(event)?;
        match name {
            "WindowsChanged" => *self = Self::snapshot(data, ids)?,
            "WindowOpenedOrChanged" => self.update(data.get("window")?, ids, false)?,
            "WindowClosed" => {
                let id = data.get("id")?.as_u64()?;
                self.apps.remove(&id)?;
                if self.focus == Some(id) {
                    self.focus = None;
                }
            }
            "WindowFocusChanged" => {
                self.focus = match data.get("id")? {
                    Value::Null => None,
                    value => Some(*self.apps.get_key_value(&value.as_u64()?)?.0),
                };
            }
            "WindowFocusTimestampChanged" | "WindowUrgencyChanged" | "WindowLayoutsChanged" => (),
            other if other.starts_with("Window") => return None,
            _ => (),
        }
        Some(())
    }

    fn sample(&self, revision: u64) -> Applications {
        Applications {
            revision,
            running: self
                .apps
                .values()
                .flatten()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .cloned()
                .collect(),
            focused: self.focus.and_then(|id| self.apps.get(&id)?.clone()),
        }
    }

    fn matches(&self, expected: &Applications) -> bool {
        let focus = self.focus.and_then(|id| self.apps.get(&id)?.as_ref());
        let running: BTreeSet<_> = self.apps.values().flatten().collect();
        focus == expected.focused.as_ref() && running.into_iter().eq(&expected.running)
    }
}

fn variant(event: &Value) -> Option<(&str, &Value)> {
    let object = event.as_object()?;
    if object.len() != 1 {
        return None;
    }
    object
        .iter()
        .next()
        .map(|(key, value)| (key.as_str(), value))
}

fn unavailable() -> Error {
    Error::other("Niri window events unavailable or ambiguous")
}

struct Frames {
    socket: UnixStream,
    pending: Vec<u8>,
    remaining: usize,
    count: usize,
}

impl Frames {
    fn next(&mut self, deadline: Option<Instant>) -> Result<Option<Value>> {
        loop {
            if let Some(end) = self.pending.iter().position(|b| *b == b'\n') {
                if end >= 262_144 || self.count == 0 {
                    return Err(unavailable());
                }
                self.count -= 1;
                let event =
                    serde_json::from_slice(&self.pending[..end]).map_err(|_| unavailable())?;
                self.pending.drain(..=end);
                return Ok(Some(event));
            }
            if self.pending.len() >= 262_144 {
                return Err(unavailable());
            }
            if let Some(end) = deadline {
                let left = end
                    .checked_duration_since(Instant::now())
                    .ok_or_else(unavailable)?;
                self.socket.set_read_timeout(Some(left))?;
            }
            let mut buf = [0; 8192];
            match self.socket.read(&mut buf) {
                Ok(0) => return Err(unavailable()),
                Ok(n) => {
                    self.remaining = self.remaining.checked_sub(n).ok_or_else(unavailable)?;
                    self.pending.extend_from_slice(&buf[..n]);
                }
                Err(e)
                    if deadline.is_none()
                        && e.kind() == ErrorKind::WouldBlock
                        && self.pending.is_empty() =>
                {
                    return Ok(None);
                }
                Err(_) => return Err(unavailable()),
            }
        }
    }
}

pub(super) struct Monitor {
    frames: Frames,
    windows: Windows,
}

impl Monitor {
    pub(super) fn start(mut socket: UnixStream, ids: &BTreeSet<String>) -> Result<Self> {
        send(&mut socket, &json!("EventStream"))?;
        let mut frames = Frames {
            socket,
            pending: Vec::new(),
            remaining: 1_048_576,
            count: 512,
        };
        let deadline = Some(Instant::now() + Duration::from_millis(500));
        if frames.next(deadline)? != Some(json!({"Ok":"Handled"})) {
            return Err(unavailable());
        }
        while let Some(event) = frames.next(deadline)? {
            let (key, data) = variant(&event).ok_or_else(unavailable)?;
            if key == "WindowsChanged" {
                let windows = Windows::snapshot(data, ids).ok_or_else(unavailable)?;
                frames.socket.set_nonblocking(true)?;
                return Ok(Self { frames, windows });
            }
            if key.starts_with("Window") {
                return Err(unavailable());
            }
        }
        Err(unavailable())
    }

    pub(super) fn observe(
        &mut self,
        client: &UnixStream,
        ids: &BTreeSet<String>,
        revision: u64,
        previous: Option<&Applications>,
    ) -> Result<Applications> {
        self.frames.count = 512;
        self.frames.remaining = 1_048_576;
        let start = tuf_protocol::BootInstant::now();
        let interval = Duration::from_secs(2);
        loop {
            while let Some(event) = self.frames.next(None)? {
                self.windows.apply(&event, ids).ok_or_else(unavailable)?;
            }
            let elapsed = start.elapsed();
            if elapsed > Duration::from_secs(3) {
                return Err(unavailable());
            }
            if elapsed >= interval || previous.is_none_or(|apps| !self.windows.matches(apps)) {
                return Ok(self.windows.sample(revision));
            }
            let mut fds = [
                PollFd::new(&self.frames.socket, PollFlags::IN),
                PollFd::new(client, PollFlags::IN),
            ];
            let timeout =
                Timespec::try_from(interval.saturating_sub(elapsed)).map_err(Error::other)?;
            poll(&mut fds, Some(&timeout))?;
            if !fds[1].revents().is_empty() {
                return Err(unavailable());
            }
        }
    }

    pub(super) fn finish(mut self, ids: &BTreeSet<String>, expected: &Applications) -> Result<()> {
        let deadline = Instant::now() + Duration::from_millis(250);
        let mut matched = self.windows.matches(expected);
        while let Some(event) = self.frames.next(None)? {
            if Instant::now() >= deadline {
                return Err(unavailable());
            }
            self.windows.apply(&event, ids).ok_or_else(unavailable)?;
            matched &= self.windows.matches(expected);
        }
        if !matched {
            return Err(Error::other(
                "configured windows or focus changed during sampling",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn ids() -> BTreeSet<String> {
        BTreeSet::from(["Editor".into(), "Game".into()])
    }

    fn initial() -> Value {
        json!({"WindowsChanged":{"windows":[
            {"id":1,"app_id":"Editor","is_focused":true,"title":"private"},
            {"id":2,"app_id":"unconfigured","is_focused":false},
            {"id":3,"app_id":"Editor","is_focused":false}
        ]}})
    }

    fn expected() -> Applications {
        Applications {
            revision: 1,
            running: vec!["Editor".into()],
            focused: Some("Editor".into()),
        }
    }

    fn open() -> Result<(Monitor, UnixStream)> {
        let (client, mut peer) = UnixStream::pair()?;
        write!(
            peer,
            "{}\n{}\n{}\n",
            json!({"Ok":"Handled"}),
            json!({"WorkspacesChanged":{"workspaces":[]}}),
            initial()
        )?;
        let monitor = Monitor::start(client, &ids())?;
        let mut request = [0; 14];
        peer.read_exact(&mut request)?;
        assert_eq!(&request, b"\"EventStream\"\n");
        Ok((monitor, peer))
    }

    #[test]
    fn watch_tracks_configured_focus_and_last_window_only() -> Result<()> {
        let (mut monitor, mut peer) = open()?;
        let (client, _reader) = UnixStream::pair()?;
        let sample = monitor.observe(&client, &ids(), 1, None)?;
        assert_eq!(sample, expected());
        send(&mut peer, &json!({"WindowFocusChanged":{"id":2}}))?;
        let background = monitor.observe(&client, &ids(), 1, Some(&sample))?;
        assert_eq!(background.focused, None);
        assert_eq!(background.running, ["Editor"]);
        send(&mut peer, &json!({"WindowClosed":{"id":1}}))?;
        send(
            &mut peer,
            &json!({"WindowOpenedOrChanged":{"window":{"id":4,"app_id":"Game","is_focused":true}}}),
        )?;
        let game = monitor.observe(&client, &ids(), 1, Some(&background))?;
        assert_eq!(game.running, ["Editor", "Game"]);
        assert_eq!(game.focused.as_deref(), Some("Game"));
        send(&mut peer, &json!({"WindowClosed":{"id":3}}))?;
        let last = monitor.observe(&client, &ids(), 1, Some(&game))?;
        assert_eq!(last.running, ["Game"]);
        send(&mut peer, &json!({"WindowsChanged":{"windows":[]}}))?;
        let empty = monitor.observe(&client, &ids(), 1, Some(&last))?;
        assert!(empty.running.is_empty() && empty.focused.is_none());
        Ok(())
    }

    #[test]
    fn watch_requires_both_peers_and_rejects_unknown_focus() -> Result<()> {
        let (client, reader) = UnixStream::pair()?;
        let (mut monitor, mut peer) = open()?;
        send(&mut peer, &json!({"WindowFocusChanged":{"id":7}}))?;
        assert!(monitor.observe(&client, &ids(), 1, None).is_err());
        let (mut monitor, peer) = open()?;
        drop(peer);
        assert!(monitor.observe(&client, &ids(), 1, None).is_err());
        let (mut monitor, _peer) = open()?;
        drop(reader);
        assert!(
            monitor
                .observe(&client, &ids(), 1, Some(&expected()))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn title_and_same_app_focus_do_not_invalidate_a_match() -> Result<()> {
        let (monitor, mut peer) = open()?;
        for event in [
            json!({"WindowOpenedOrChanged":{"window":{"id":1,"app_id":"Editor","is_focused":true,"title":"changed private"}}}),
            json!({"WindowFocusChanged":{"id":3}}),
            json!({"WindowClosed":{"id":1}}),
            json!({"WindowOpenedOrChanged":{"window":{"id":2,"app_id":null,"is_focused":false}}}),
            json!({"WindowLayoutsChanged":{"changes":[]}}),
        ] {
            send(&mut peer, &event)?;
        }
        monitor.finish(&ids(), &expected())
    }

    #[test]
    fn returning_to_initial_state_does_not_erase_a_change() -> Result<()> {
        for event in [
            json!({"WindowFocusChanged":{"id":2}}),
            json!({"WindowFocusChanged":{"id":null}}),
            json!({"WindowClosed":{"id":1}}),
            json!({"WindowsChanged":{"windows":[]}}),
            json!({"WindowOpenedOrChanged":{"window":{"id":2,"app_id":"Game","is_focused":false}}}),
        ] {
            let (monitor, mut peer) = open()?;
            send(&mut peer, &event)?;
            send(&mut peer, &initial())?;
            let error = monitor.finish(&ids(), &expected()).unwrap_err();
            assert!(error.to_string().contains("focus changed"));
        }
        Ok(())
    }

    #[test]
    fn invalid_or_interrupted_events_fail_without_disclosing_contents() -> Result<()> {
        for bytes in [
            "private\n",
            "{\"WindowFocusChanged\":",
            "{\"WindowClosed\":{\"id\":4}}\n",
            "{\"WindowFocusChanged\":{\"id\":4}}\n",
            "{}\n",
            "{\"Private\":{}}\n".repeat(513).as_str(),
        ] {
            let (monitor, mut peer) = open()?;
            peer.write_all(bytes.as_bytes())?;
            let error = monitor.finish(&ids(), &expected()).unwrap_err();
            assert_eq!(error.to_string(), unavailable().to_string());
        }
        let (monitor, peer) = open()?;
        drop(peer);
        assert!(monitor.finish(&ids(), &expected()).is_err());
        Ok(())
    }

    #[test]
    fn ambiguous_initial_state_is_rejected() {
        for field in ["id", "is_focused"] {
            let mut event = initial();
            let windows = &mut event["WindowsChanged"]["windows"];
            windows[1][field] = windows[0][field].clone();
            assert!(Windows::snapshot(&event["WindowsChanged"], &ids()).is_none());
        }
    }
}
