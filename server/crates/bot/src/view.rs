//! Scripted tile states: `--view <bot>:<state>@<s>,<state>@<s>…`, where a
//! state is `full` (1280×720), `WxH` or `hidden`.

use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};

/// How one bot's tile is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tile {
    /// Shown at this size (physical pixels).
    Shown(u32, u32),
    /// Not shown.
    Hidden,
}

/// One step of a timeline: from `at` (since the bot started receiving).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub at: Duration,
    pub tile: Tile,
}

/// Parse `<bot>:<steps>` into the bot index and its steps, in time order.
pub fn parse(spec: &str) -> Result<(usize, Vec<Step>)> {
    let (bot, steps) = spec.split_once(':').ok_or_else(|| anyhow!("--view {spec:?}: expected <bot>:<steps>"))?;
    let bot = bot.trim().parse().with_context(|| format!("--view {spec:?}: bot index"))?;
    let mut parsed = steps.split(',').map(|s| step(s.trim()).with_context(|| format!("--view {spec:?}"))).collect::<Result<Vec<_>>>()?;
    parsed.sort_by_key(|s| s.at);
    Ok((bot, parsed))
}

fn step(s: &str) -> Result<Step> {
    let (state, at) = s.split_once('@').ok_or_else(|| anyhow!("step {s:?}: expected <state>@<seconds>"))?;
    let secs: f64 = at.trim_end_matches('s').parse().with_context(|| format!("step {s:?}: seconds"))?;
    if !(secs.is_finite() && secs >= 0.0) {
        bail!("step {s:?}: bad time");
    }
    let tile = match state {
        "full" => Tile::Shown(1280, 720),
        "hidden" => Tile::Hidden,
        size => {
            let (w, h) = size.split_once('x').ok_or_else(|| anyhow!("step {s:?}: state is full, hidden or WxH"))?;
            let (w, h): (u32, u32) = (w.parse()?, h.parse()?);
            if w == 0 || h == 0 {
                bail!("step {s:?}: size must be positive");
            }
            Tile::Shown(w, h)
        }
    };
    Ok(Step { at: Duration::from_secs_f64(secs), tile })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_timelines() {
        let (bot, steps) = parse("1:hidden@20s,full@0,640x360@7.5s").unwrap();
        assert_eq!(bot, 1);
        assert_eq!(
            steps,
            [
                Step { at: Duration::ZERO, tile: Tile::Shown(1280, 720) },
                Step { at: Duration::from_millis(7500), tile: Tile::Shown(640, 360) },
                Step { at: Duration::from_secs(20), tile: Tile::Hidden },
            ]
        );
        for bad in ["full@0", "x:full@0", "0:big@0", "0:0x10@0", "0:full", "0:full@-1"] {
            assert!(parse(bad).is_err(), "{bad} should fail");
        }
    }
}

/// One step of a network timeline (`--net`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetStep {
    pub at: Duration,
    pub shape: crate::shaper::Shape,
}

/// Parse `<bot>:<shape>@<s>,…` where a shape is `off` or
/// `<kbps>[/<loss%>][+<delay ms>]`, e.g. `400/3+150`.
pub fn parse_net(spec: &str) -> Result<(usize, Vec<NetStep>)> {
    let (bot, steps) = spec.split_once(':').ok_or_else(|| anyhow!("--net {spec:?}: expected <bot>:<steps>"))?;
    let bot = bot.trim().parse().with_context(|| format!("--net {spec:?}: bot index"))?;
    let mut parsed = steps.split(',').map(|s| net_step(s.trim()).with_context(|| format!("--net {spec:?}"))).collect::<Result<Vec<_>>>()?;
    parsed.sort_by_key(|s| s.at);
    Ok((bot, parsed))
}

fn net_step(s: &str) -> Result<NetStep> {
    let (shape, at) = s.split_once('@').ok_or_else(|| anyhow!("step {s:?}: expected <shape>@<seconds>"))?;
    let secs: f64 = at.trim_end_matches('s').parse().with_context(|| format!("step {s:?}: seconds"))?;
    if !(secs.is_finite() && secs >= 0.0) {
        bail!("step {s:?}: bad time");
    }
    let shape = if shape == "off" {
        crate::shaper::Shape::OFF
    } else {
        let (rest, delay) = shape.split_once('+').map_or((shape, None), |(r, d)| (r, Some(d)));
        let (kbps, loss) = rest.split_once('/').map_or((rest, None), |(k, l)| (k, Some(l)));
        let kbps: u32 = kbps.parse().with_context(|| format!("step {s:?}: kbps"))?;
        let loss_percent: f64 = loss.map_or(Ok(0.0), str::parse).with_context(|| format!("step {s:?}: loss %"))?;
        let delay_ms: u64 = delay.map_or(Ok(0), str::parse).with_context(|| format!("step {s:?}: delay ms"))?;
        if kbps == 0 || !(0.0..=100.0).contains(&loss_percent) {
            bail!("step {s:?}: kbps must be positive and loss 0-100");
        }
        crate::shaper::Shape { kbps: Some(kbps), loss_percent, delay: Duration::from_millis(delay_ms) }
    };
    Ok(NetStep { at: Duration::from_secs_f64(secs), shape })
}

#[cfg(test)]
mod net_tests {
    use super::*;
    use crate::shaper::Shape;

    #[test]
    fn parses_network_timelines() {
        let (bot, steps) = parse_net("0:400/3+150@15,off@0,80@30").unwrap();
        assert_eq!(bot, 0);
        assert_eq!(steps[0], NetStep { at: Duration::ZERO, shape: Shape::OFF });
        assert_eq!(steps[1], NetStep { at: Duration::from_secs(15), shape: Shape { kbps: Some(400), loss_percent: 3.0, delay: Duration::from_millis(150) } });
        assert_eq!(steps[2].shape, Shape { kbps: Some(80), loss_percent: 0.0, delay: Duration::ZERO });
        for bad in ["0:fast@0", "0:0@0", "0:400/120@0", "0:400@x"] {
            assert!(parse_net(bad).is_err(), "{bad} should fail");
        }
    }
}
