use std::env;
use std::fs::{self, File};
use std::path::PathBuf;
use std::process::{self, Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const FLOCK: &str = env!("CARGO_BIN_EXE_flock");
const LOCK: &str = "test lock";
const MISSING_COMMAND: &str = "./missing.exe";

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        let name = format!(
            "flock-{}-{}",
            process::id(),
            thread::current().name().unwrap()
        );
        let path = env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(FLOCK)
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn assert_silent_exit(output: Output, code: i32) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn rejects_invalid_arguments_before_opening_the_file() {
    let sandbox = Sandbox::new();
    for args in [
        &[][..],
        &[LOCK],
        &["", FLOCK],
        &[LOCK, ""],
        &["-z", LOCK, FLOCK],
        &["-w"],
        &["-n", "-w", "-1", LOCK, FLOCK],
        &["-w", "NaN", LOCK, FLOCK],
        &["-w", "inf", LOCK, FLOCK],
        &["-E"],
        &["-E", "-1", LOCK, FLOCK],
        &["-E", "256", LOCK, FLOCK],
        &["-E", "1.5", LOCK, FLOCK],
    ] {
        let output = sandbox.run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(!output.stderr.is_empty(), "{args:?}");
        assert!(!sandbox.0.join(LOCK).exists(), "{args:?}");
    }
}

#[test]
fn holds_the_lock_for_the_child_and_preserves_the_file() {
    let sandbox = Sandbox::new();
    let path = sandbox.0.join(LOCK);
    fs::write(&path, b"keep").unwrap();
    for options in [&[][..], &["-s"]] {
        let mut args = options.to_vec();
        args.extend([LOCK, FLOCK, "-n", "-E", "37", LOCK, MISSING_COMMAND]);
        assert_silent_exit(sandbox.run(&args), 37);
        File::open(&path).unwrap().try_lock().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"keep");
    }
}

#[test]
fn only_shared_locks_can_coexist_on_the_same_file() {
    let sandbox = Sandbox::new();
    let holder = File::create_new(sandbox.0.join(LOCK)).unwrap();
    holder.lock_shared().unwrap();
    assert_silent_exit(sandbox.run(&["-s", "-x", "-n", LOCK, MISSING_COMMAND]), 1);

    let child = env::current_exe().unwrap();
    let child = child.to_str().unwrap();
    assert_silent_exit(sandbox.run(&["-x", "-s", "-n", LOCK, child, "--list"]), 0);
    assert_silent_exit(sandbox.run(&["-n", "other", child, "--list"]), 0);

    holder.unlock().unwrap();
    holder.lock().unwrap();
    assert_silent_exit(sandbox.run(&["-s", "-w", "0", LOCK, MISSING_COMMAND]), 1);
}

#[test]
fn times_out_without_running_the_command() {
    let sandbox = Sandbox::new();
    let holder = File::create_new(sandbox.0.join(LOCK)).unwrap();
    holder.lock().unwrap();
    let start = Instant::now();
    let output = sandbox.run(&[
        "-w",
        "0",
        "-w",
        "0.05",
        "-E",
        "0",
        "-E",
        "255",
        LOCK,
        MISSING_COMMAND,
    ]);
    assert_silent_exit(output, 255);
    assert!(start.elapsed() >= Duration::from_millis(50));
}

fn spawn_with_marker(sandbox: &Sandbox, marker: &std::path::Path) -> Child {
    Command::new(FLOCK)
        .args(["-w", "10"])
        .arg(sandbox.0.join(LOCK))
        .arg(env::current_exe().unwrap())
        .args(["--exact", "can_reacquire_after_killing_the_holder"])
        .env("FLOCK_TEST_READY", marker)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

fn start_holder(sandbox: &Sandbox) -> Child {
    let ready = sandbox.0.join("ready");
    let mut holder = spawn_with_marker(sandbox, &ready);
    let start = Instant::now();
    while !ready.exists() {
        assert!(holder.try_wait().unwrap().is_none(), "holder exited early");
        if start.elapsed() >= Duration::from_secs(10) {
            holder.kill().unwrap();
            holder.wait_with_output().unwrap();
            panic!("holder did not start its command");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let probe = File::open(sandbox.0.join(LOCK)).unwrap();
    assert!(matches!(
        probe.try_lock(),
        Err(fs::TryLockError::WouldBlock)
    ));
    holder
}

#[test]
fn runs_the_waiting_command_only_after_release() {
    let sandbox = Sandbox::new();
    let holder = start_holder(&sandbox);
    let executed = sandbox.0.join("executed");
    let mut waiter = spawn_with_marker(&sandbox, &executed);
    thread::sleep(Duration::from_millis(100));
    assert!(waiter.try_wait().unwrap().is_none(), "waiter exited early");
    assert!(!executed.exists(), "command ran while the lock was held");

    assert!(holder.wait_with_output().unwrap().status.success());
    assert!(waiter.wait_with_output().unwrap().status.success());
    assert!(executed.exists(), "command did not run after release");
}

#[test]
fn can_reacquire_after_killing_the_holder() {
    if let Some(ready) = env::var_os("FLOCK_TEST_READY") {
        File::create_new(ready).unwrap();
        std::io::stdin().read_line(&mut String::new()).unwrap();
        return;
    }

    let sandbox = Sandbox::new();
    let mut holder = start_holder(&sandbox);
    holder.kill().unwrap();
    assert!(!holder.wait_with_output().unwrap().status.success());
    let child = env::current_exe().unwrap();
    assert_silent_exit(
        sandbox.run(&["-n", LOCK, child.to_str().unwrap(), "--list"]),
        0,
    );
}

#[test]
fn forwards_arguments_and_returns_the_child_exit_code() {
    if env::var_os("FLOCK_TEST_CHILD").is_some() {
        let args: Vec<_> = env::args().skip(4).collect();
        assert_eq!(args, ["", "two words", "-n", "-E"]);
        process::exit(42);
    }

    let sandbox = Sandbox::new();
    let output = Command::new(FLOCK)
        .current_dir(&sandbox.0)
        .env("FLOCK_TEST_CHILD", "1")
        .args(["-w", "0", LOCK])
        .arg(env::current_exe().unwrap())
        .args([
            "--exact",
            "forwards_arguments_and_returns_the_child_exit_code",
            "--",
            "",
            "two words",
            "-n",
            "-E",
        ])
        .output()
        .unwrap();
    assert_silent_exit(output, 42);
}

#[test]
fn reports_the_failed_path_and_releases_the_lock_on_spawn_failure() {
    let sandbox = Sandbox::new();
    for (args, target) in [
        (["missing/file", FLOCK], "missing/file"),
        ([LOCK, MISSING_COMMAND], MISSING_COMMAND),
    ] {
        let output = sandbox.run(&args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(target),
            "{output:?}"
        );
    }
    File::open(sandbox.0.join(LOCK))
        .unwrap()
        .try_lock()
        .unwrap();
}
