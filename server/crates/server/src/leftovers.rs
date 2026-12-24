//! ffmpeg processes that outlived their server. One that's killed or
//! crashes can't stop its children, and an ffmpeg waiting for media that no
//! longer comes never ends: a composite keeps drawing its last picture, at
//! full speed. Each start leaves a note in its folder, and the next server
//! ends what's still running before it looks at the files.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ring::digest::{digest, SHA256};

/// `.ffmpeg-<pid>` holds a hash of the process's command line: a pid may be
/// somebody else's by then, and a command line may have a stream key in it.
const NOTE: &str = ".ffmpeg-";
/// Asked to finish, an ffmpeg gets this long to complete its file.
const GRACE: Duration = Duration::from_secs(5);

fn hash(command: &str) -> String {
    digest(&SHA256, command.as_bytes()).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Remember a process started in `dir`. A note of one that has ended does no
/// harm, so nobody has to take it away.
pub fn note(dir: &Path, pid: Option<u32>, program: &Path, args: &[String]) {
    let Some(pid) = pid else { return };
    let command = std::iter::once(program.to_string_lossy().into_owned()).chain(args.iter().cloned()).collect::<Vec<_>>().join(" ");
    if let Err(error) = std::fs::write(dir.join(format!("{NOTE}{pid}")), hash(&command)) {
        tracing::warn!(%error, "ffmpeg not noted: if this server is killed, it stays");
    }
}

/// End what an earlier server left running under `egress_dir`. Before this
/// one starts any of its own.
pub fn end(egress_dir: &Path) {
    let notes = notes(egress_dir);
    if notes.is_empty() {
        return;
    }
    let left = running(&notes);
    if !left.is_empty() {
        tracing::warn!(processes = left.len(), "ending ffmpeg processes that an earlier server left behind");
        kill("-INT", &left);
        let asked = Instant::now();
        while asked.elapsed() < GRACE && !running(&notes).is_empty() {
            std::thread::sleep(Duration::from_millis(100));
        }
        kill("-KILL", &running(&notes));
    }
    for (path, ..) in &notes {
        let _ = std::fs::remove_file(path);
    }
}

type Note = (PathBuf, u32, String);

fn notes(egress_dir: &Path) -> Vec<Note> {
    let files = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| Some(e.ok()?.path())).collect::<Vec<_>>();
    let note = |path: PathBuf| {
        let pid = path.file_name()?.to_str()?.strip_prefix(NOTE)?.parse().ok()?;
        let hash = std::fs::read_to_string(&path).ok()?;
        Some((path, pid, hash))
    };
    files(egress_dir).iter().flat_map(|dir| files(dir)).filter_map(note).collect()
}

/// Which of them still run, as the same command.
fn running(notes: &[Note]) -> Vec<u32> {
    let pids = notes.iter().map(|(_, pid, _)| pid.to_string()).collect::<Vec<_>>().join(",");
    let out = match Command::new("ps").args(["-ww", "-o", "pid=,args=", "-p", &pids]).output() {
        Ok(out) => String::from_utf8_lossy(&out.stdout).into_owned(),
        Err(error) => {
            tracing::warn!(%error, "can't look for ffmpeg processes left behind: no ps");
            return vec![];
        }
    };
    let now: Vec<(u32, String)> = out.lines().filter_map(|l| l.trim_start().split_once(' ')).filter_map(|(pid, args)| Some((pid.parse().ok()?, hash(args.trim())))).collect();
    notes.iter().filter(|(_, pid, hash)| now.iter().any(|(p, h)| p == pid && h == hash)).map(|(_, pid, _)| *pid).collect()
}

fn kill(signal: &str, pids: &[u32]) {
    if !pids.is_empty() {
        let _ = Command::new("kill").arg(signal).args(pids.iter().map(u32::to_string)).status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ffmpeg that would run for a minute.
    fn start(dir: &Path, more: &[&str]) -> std::process::Child {
        let args: Vec<String> = ["-loglevel", "error", "-re", "-f", "lavfi", "-i", "testsrc=d=60:s=64x64:r=5"].iter().chain(more).map(ToString::to_string).collect();
        let child = Command::new("ffmpeg").args(&args).current_dir(dir).stdin(std::process::Stdio::null()).spawn().unwrap();
        note(dir, Some(child.id()), Path::new("ffmpeg"), &args);
        child
    }

    #[test]
    fn only_what_was_left_behind_is_ended() {
        let root = std::env::temp_dir().join(format!("allez-leftovers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b) = (root.join("eg_a"), root.join("eg_b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        end(&root);
        let mut left = start(&a, &["-metadata", "title=a key  s3cret", "-f", "matroska", "a.mkv"]);
        // The pid is another's now: the note says something else.
        let mut other = start(&b, &["-f", "null", "-"]);
        std::fs::write(b.join(format!("{NOTE}{}", other.id())), hash("ffmpeg old")).unwrap();
        std::thread::sleep(Duration::from_millis(1_500));
        let noted = std::fs::read_to_string(a.join(format!("{NOTE}{}", left.id()))).unwrap();
        assert!(noted.len() == 64 && !noted.contains("s3cret"));
        // It's this test's child, so somebody has to collect it.
        let waiting = std::thread::spawn(move || left.wait().unwrap());
        end(&root);
        // Asked, not killed: it ended by itself and finished its file.
        assert!(waiting.join().unwrap().code().is_some());
        let length = Command::new("ffprobe").args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"]).arg(a.join("a.mkv")).output().unwrap();
        assert!(String::from_utf8_lossy(&length.stdout).trim().parse::<f64>().unwrap() > 0.5);
        assert!(other.try_wait().unwrap().is_none(), "not ours: left alone");
        assert!(notes(&root).is_empty());
        other.kill().unwrap();
        other.wait().unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }
}
