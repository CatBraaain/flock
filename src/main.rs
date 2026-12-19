use std::env;
use std::fs::{File, TryLockError};
use std::io;
use std::path::PathBuf;
use std::process::{self, Command};
use std::thread;
use std::time::{Duration, Instant};

enum LockMode {
    Exclusive,
    Shared,
}

struct Invocation {
    mode: LockMode,
    timeout: Option<Duration>,
    conflict_code: u8,
    lockfile: PathBuf,
    command: Command,
}

fn main() {
    match run() {
        Ok(code) => process::exit(code),
        Err(message) => {
            eprintln!("flock: {message}");
            process::exit(2);
        }
    }
}

fn run() -> Result<i32, String> {
    let mut invocation = parse_args()?;
    let path = &invocation.lockfile;
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|err| format!("cannot open {}: {err}", path.display()))?;

    let acquired = acquire(&file, invocation.mode, invocation.timeout)
        .map_err(|err| format!("cannot lock {}: {err}", path.display()))?;
    if !acquired {
        return Ok(invocation.conflict_code.into());
    }

    let command = &mut invocation.command;
    let status = command.status().map_err(|err| {
        format!(
            "cannot run {}: {err}",
            command.get_program().to_string_lossy()
        )
    })?;
    Ok(status.code().unwrap_or(1))
}

fn parse_args() -> Result<Invocation, String> {
    let mut args = env::args_os().skip(1);
    let mut mode = LockMode::Exclusive;
    let mut no_wait = false;
    let mut timeout = None;
    let mut conflict_code = 1;

    let lockfile = loop {
        let arg = args.next().ok_or("missing lockfile")?;
        match arg.as_encoded_bytes() {
            b"-x" => mode = LockMode::Exclusive,
            b"-s" => mode = LockMode::Shared,
            b"-n" => no_wait = true,
            b"-w" => {
                let seconds = args
                    .next()
                    .and_then(|arg| arg.to_str()?.parse::<f64>().ok())
                    .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
                    .ok_or("-w requires a finite, nonnegative number of seconds")?;
                timeout = Some(Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX));
            }
            b"-E" => {
                conflict_code = args
                    .next()
                    .and_then(|arg| arg.to_str()?.parse::<u8>().ok())
                    .ok_or("-E requires an integer from 0 to 255")?;
            }
            [b'-', ..] => return Err(format!("unknown option: {}", arg.to_string_lossy())),
            [] => return Err("empty lockfile path".into()),
            _ => break PathBuf::from(arg),
        }
    };

    let program = args
        .next()
        .filter(|arg| !arg.is_empty())
        .ok_or("missing or empty command")?;
    let mut command = Command::new(program);
    command.args(args);
    Ok(Invocation {
        mode,
        timeout: if no_wait {
            Some(Duration::ZERO)
        } else {
            timeout
        },
        conflict_code,
        lockfile,
        command,
    })
}

fn acquire(file: &File, mode: LockMode, timeout: Option<Duration>) -> io::Result<bool> {
    let Some(timeout) = timeout else {
        match mode {
            LockMode::Exclusive => file.lock()?,
            LockMode::Shared => file.lock_shared()?,
        }
        return Ok(true);
    };

    const RETRY_INTERVAL: Duration = Duration::from_millis(1);
    let start = Instant::now();
    loop {
        let result = match mode {
            LockMode::Exclusive => file.try_lock(),
            LockMode::Shared => file.try_lock_shared(),
        };
        match result {
            Ok(()) => return Ok(true),
            Err(TryLockError::Error(err)) => return Err(err),
            Err(TryLockError::WouldBlock) => (),
        }

        let remaining = timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Ok(false);
        }
        thread::sleep(remaining.min(RETRY_INTERVAL));
        if start.elapsed() >= timeout {
            return Ok(false);
        }
    }
}
