//! Stands in for `larp-launcher.exe --prepare-shaders` in the tests. It writes
//! the same report, stops when its input closes, and keeps what it finished.

use std::{fs, io::Read, sync::mpsc, time::Duration};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    assert_eq!(args, ["--prepare-shaders", "--supervised"]);
    assert_eq!(std::env::var("LMB_LAUNCHER_PARENT").as_deref(), Ok("1"));
    let mode = fs::read_to_string("mode.txt").unwrap_or_default();
    let report = |stage: &str, done: u64, message: &str| {
        fs::create_dir_all("logs").unwrap();
        let text = format!(
            r#"{{"stage":"{stage}","done":{done},"total":40,"ready":0,"refused":0,"fault":null,"message":"{message}"}}"#
        );
        fs::write("logs/shader-prep.json.new", text).unwrap();
        // Setup may be reading the last report at this moment.
        while fs::rename("logs/shader-prep.json.new", "logs/shader-prep.json").is_err() {
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    if mode == "fail" {
        report("failed", 0, "The drive with the shader cache is full.");
        std::process::exit(1);
    }
    if mode == "busy" {
        std::process::exit(3);
    }
    if mode == "nothing" {
        report("nothing", 0, "");
        return;
    }
    let (send, stop) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        let _ = send.send(());
    });
    let done = || {
        fs::read_to_string("done.txt")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    };
    // Slow enough to be stopped halfway on any machine.
    let step = if mode == "slow" { 2000 } else { 25 };
    for n in done()..40 {
        report("compiling", n, "");
        if stop.recv_timeout(Duration::from_millis(step)).is_ok() {
            report("canceled", n, "");
            std::process::exit(2);
        }
        fs::write("done.txt", (n + 1).to_string()).unwrap();
    }
    report("done", 40, "");
}
