//! How busy a process is, thread by thread: each mediasoup worker is a
//! thread, so the busiest one shows whether a single core is the limit.

use std::collections::HashMap;
use std::time::Instant;

/// CPU seconds each thread has used.
type Used = HashMap<String, f64>;

/// `[[h:]m:]s.ss`, as `ps` writes it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn seconds(text: &str) -> Option<f64> {
    text.split(':').try_fold(0.0, |total, part| part.parse::<f64>().ok().map(|n| total * 60.0 + n))
}

/// macOS numbers no threads; `ps` keeps their order, new ones last.
#[cfg(target_os = "macos")]
fn used(pid: u32) -> Used {
    let Ok(out) = std::process::Command::new("ps").args(["-M", "-p", &pid.to_string()]).output() else { return Used::new() };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .skip(1)
        .enumerate()
        .filter_map(|(i, line)| {
            let times: Vec<f64> = line.split_whitespace().filter(|w| w.contains(':') && w.contains('.')).filter_map(seconds).take(2).collect();
            Some((i.to_string(), times.iter().sum())).filter(|_| times.len() == 2)
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn used(pid: u32) -> Used {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return Used::new() };
    tasks
        .flatten()
        .filter_map(|task| {
            let stat = std::fs::read_to_string(task.path().join("stat")).ok()?;
            // After the name, which may hold spaces; ticks are 1/100 s on Linux.
            let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
            let ticks = fields.get(11)?.parse::<f64>().ok()? + fields.get(12)?.parse::<f64>().ok()?;
            Some((task.file_name().to_string_lossy().into_owned(), ticks / 100.0))
        })
        .collect()
}

/// A process being watched.
#[derive(Debug)]
pub struct Watch {
    pid: u32,
    since: Instant,
    used: Used,
}

/// In percent of one core.
#[derive(Debug, Clone, Copy, Default)]
pub struct Busy {
    pub total: f64,
    pub busiest_thread: f64,
}

impl Watch {
    pub fn new(pid: u32) -> Self {
        Self { pid, since: Instant::now(), used: used(pid) }
    }

    /// Since the last call.
    pub fn take(&mut self) -> Busy {
        let next = Self::new(self.pid);
        let elapsed = next.since.duration_since(self.since).as_secs_f64().max(0.001);
        let mut busy = Busy::default();
        for (thread, now) in &next.used {
            let percent = (now - self.used.get(thread).copied().unwrap_or(0.0)).max(0.0) * 100.0 / elapsed;
            busy.total += percent;
            busy.busiest_thread = busy.busiest_thread.max(percent);
        }
        *self = next;
        busy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ps_times_and_this_process() {
        assert_eq!(seconds("0:01.50"), Some(1.5));
        assert_eq!(seconds("1:02:03.00"), Some(3723.0));
        assert_eq!(seconds("x"), None);
        let mut watch = Watch::new(std::process::id());
        let until = Instant::now() + std::time::Duration::from_millis(300);
        while Instant::now() < until {
            std::hint::spin_loop();
        }
        let busy = watch.take();
        assert!(busy.busiest_thread > 30.0 && busy.total >= busy.busiest_thread, "{busy:?}");
    }
}
