const EXPECTED: [u8; 32] = [
    226, 126, 229, 24, 96, 199, 42, 221, 47, 213, 109, 126, 178, 201, 60, 111, 212, 127, 124, 209,
    27, 55, 137, 247, 218, 126, 217, 66, 167, 108, 203, 160,
];
use crate::{MAX, Request, now_ms, result, submit};
use ring::pbkdf2;
use rustix::process::{geteuid, getuid};
use serde_json::{Value, json};
use std::{
    io::{Error, Read, Result, Write},
    num::NonZeroU32,
    os::unix::net::UnixStream,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tuf_core::benchmark::{BASELINE_BATCHES, BASELINE_FIXTURE, MAX_BATCH_MS, MAX_RUN_MS};

fn batch() -> Result<()> {
    let rounds = NonZeroU32::new(10_000).ok_or_else(|| Error::other("invalid fixture"))?;
    pbkdf2::verify(
        pbkdf2::PBKDF2_HMAC_SHA256,
        rounds,
        b"benchmark",
        b"tuf",
        &EXPECTED,
    )
    .map_err(|_| Error::other("incorrect CPU result; stop testing"))
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(Error::other("CPU baseline cancelled"));
    }
    Ok(())
}

fn execute(
    mut socket: UnixStream,
    cancel: &AtomicBool,
    mut work: impl FnMut() -> Result<()>,
) -> Result<Value> {
    let mut start = None;
    let mut work_time = Duration::ZERO;
    for index in 1..=BASELINE_BATCHES {
        check(cancel)?;
        let mut permit = [0; 9];
        socket.read_exact(&mut permit[..1])?;
        if permit[0] == b'{' {
            let input = (&permit[..1]).chain(socket.take(MAX));
            result(&serde_json::from_reader(input)?)?;
            return Err(Error::other("premature CPU baseline receipt"));
        }
        if permit[0] != index {
            return Err(Error::other("invalid CPU baseline permit"));
        }
        socket.read_exact(&mut permit[1..])?;
        let at = u64::from_le_bytes(permit[1..].try_into().map_err(Error::other)?);
        let first = *start.get_or_insert(at);
        let now = now_ms();
        if now.checked_sub(at).is_none_or(|gap| gap > MAX_BATCH_MS)
            || now.checked_sub(first).is_none_or(|gap| gap > MAX_RUN_MS)
        {
            return Err(Error::other("expired CPU baseline permit"));
        }
        check(cancel)?;
        let before = std::time::Instant::now();
        work()?;
        work_time += before.elapsed();
        check(cancel)?;
        socket.write_all(&[index])?;
    }
    let mut data = result(&serde_json::from_reader(socket.take(MAX))?)?;
    check(cancel)?;
    if data["kind"] != "cpu_benchmark_baseline"
        || data["fixture"] != BASELINE_FIXTURE
        || data["threads"] != 1
        || data["batches"] != BASELINE_BATCHES
        || data["environment_rechecked"] != true
        || data["applied"] != false
        || !data["elapsed_ms"]
            .as_u64()
            .is_some_and(|ms| (1..=MAX_RUN_MS).contains(&ms))
    {
        return Err(Error::other("CPU baseline not confirmed"));
    }
    data["outcome"] = json!("correct");
    data["work_us"] = json!(work_time.as_micros());
    Ok(data)
}

#[doc=include_str!("../../docs/transport.md")]
pub fn run(cancel: &AtomicBool) -> Result<Value> {
    if geteuid().is_root() || getuid() != geteuid() {
        return Err(Error::other(
            "CPU baseline requires a normal user, never sudo",
        ));
    }
    check(cancel)?;
    let socket = submit(Request::BenchmarkBaseline {}, Duration::from_secs(5))?;
    execute(socket, cancel, batch)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_incorrect_or_missing_permits_never_start_work() -> Result<()> {
        let mut calls = 0;
        for (id, at) in [
            (1, u64::MAX),
            (2, now_ms()),
            (1, now_ms().saturating_sub(MAX_BATCH_MS + 1)),
        ] {
            let (client, mut server) = UnixStream::pair()?;
            server.write_all(&[id])?;
            server.write_all(&at.to_le_bytes())?;
            drop(server);
            assert!(
                execute(client, &AtomicBool::new(false), || {
                    calls += 1;
                    Ok(())
                })
                .is_err()
            );
        }
        assert_eq!(calls, 0);
        Ok(())
    }
    #[test]
    fn cancellation_or_incorrect_result_suppresses_ack() -> Result<()> {
        for incorrect in [false, true] {
            let (client, mut server) = UnixStream::pair()?;
            server.write_all(&[1])?;
            server.write_all(&now_ms().to_le_bytes())?;
            let cancel = AtomicBool::new(false);
            let failure = execute(client, &cancel, || {
                if incorrect {
                    return Err(Error::other("wrong result"));
                }
                cancel.store(true, Ordering::Release);
                Ok(())
            })
            .unwrap_err();
            assert_eq!(
                failure.to_string(),
                if incorrect {
                    "wrong result"
                } else {
                    "CPU baseline cancelled"
                }
            );
            assert_eq!(server.read(&mut [0])?, 0);
        }
        Ok(())
    }
}
