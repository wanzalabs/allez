//! Composite layouts: where each video goes
//! on the canvas. Pure functions, so the engine decides the picture and
//! the runner only draws it. Tiles are drawn in order: later ones on top.

/// A tile: `(x, y, w, h)` on the canvas, all even (yuv420p).
pub type Tile = (u16, u16, u16, u16);

/// How the composite arranges its videos.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Layout {
    /// Everyone in equal tiles.
    #[default]
    Grid,
    /// One person big, the other cameras in a strip beside them (below,
    /// on portrait). `focus` is that person (user id); none (or nobody
    /// with a camera) means the first host's camera.
    Spotlight {
        /// The user id in the main tile.
        focus: Option<String>,
    },
    /// "Presentation": the first screen share big, the cameras in the
    /// strip, its owner's first. No screen share means `Spotlight`.
    Screen,
    /// Whatever the room's scene says now (the `scene` state key, set by
    /// the host); resolved with [`scene`] before arranging.
    Scene,
}

/// The room state key a host sets to switch the scene: `{"layout":
/// "grid" | "spotlight" | "screen", "focus"?: "<user id>"}`.
pub const SCENE_KEY: &str = "scene";

/// The layout a scene value (raw JSON, as room state stores it) asks for.
/// Missing, malformed or unknown means `Grid`, so a bad write never breaks
/// a recording.
#[must_use]
pub fn scene(value: Option<&str>) -> Layout {
    #[derive(serde::Deserialize)]
    struct Value {
        layout: String,
        focus: Option<String>,
    }
    value
        .and_then(|v| serde_json::from_str::<Value>(v).ok())
        .and_then(|v| Layout::parse(&v.layout, v.focus))
        .filter(|l| *l != Layout::Scene)
        .unwrap_or(Layout::Grid)
}

impl Layout {
    /// Parse a request's or a scene's layout name.
    #[must_use]
    pub fn parse(name: &str, focus: Option<String>) -> Option<Self> {
        match name {
            "grid" => Some(Self::Grid),
            "spotlight" => Some(Self::Spotlight { focus }),
            "screen" => Some(Self::Screen),
            "scene" => Some(Self::Scene),
            _ => None,
        }
    }
}

/// A video that may be on the canvas, in join order (hosts are flagged).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Video<T> {
    /// The track.
    pub track: T,
    /// Its owner's user id.
    pub owner: String,
    /// A screen share (else a camera).
    pub screen: bool,
    /// Its owner is a host.
    pub host: bool,
}

/// Most thumbnails next to a spotlight.
pub const MAX_THUMBS: usize = 4;

fn even(v: u32) -> u16 {
    u16::try_from(v & !1).unwrap_or(u16::MAX)
}

/// Where tile `i` of `n` goes in a grid: the smallest square of columns
/// that fits, rows as needed, centred; tiles keep the canvas's aspect. Two
/// or more tiles get a gutter between them and around them (1/64 of the
/// canvas's long side); one tile fills the canvas.
#[must_use]
pub fn grid(n: usize, width: u16, height: u16) -> Vec<Tile> {
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![(0, 0, width, height)];
    }
    let mut cols = 1;
    while cols * cols < n {
        cols += 1;
    }
    let rows = n.div_ceil(cols);
    let (cw, ch) = (usize::from(width), usize::from(height));
    let gap = (cw.max(ch) / 64) & !1;
    let evenu = |v: usize| u16::try_from(v & !1).unwrap_or(u16::MAX);
    let (tw, th) = (evenu(cw.saturating_sub(gap * (cols + 1)) / cols), evenu(ch.saturating_sub(gap * (rows + 1)) / rows));
    // Keep tiles 16:9 for landscape canvases, 9:16 for portrait ones.
    let (tw, th) = if width >= height { (tw.min(evenu(usize::from(th) * 16 / 9)), th.min(evenu(usize::from(tw) * 9 / 16))) } else { (tw.min(evenu(usize::from(th) * 9 / 16)), th.min(evenu(usize::from(tw) * 16 / 9))) };
    let (sw, sh) = (usize::from(tw) + gap, usize::from(th) + gap);
    let x0 = cw.saturating_sub(sw * cols - gap) / 2;
    let y0 = ch.saturating_sub(sh * rows - gap) / 2;
    (0..n)
        .map(|i| {
            let (c, r) = (i % cols, i / cols);
            // A partly filled last row is centred, as in Meet.
            let shift = if r + 1 == rows { (cols * rows - n) * sw / 2 } else { 0 };
            (evenu(x0 + shift + c * sw), evenu(y0 + r * sh), tw, th)
        })
        .collect()
}

/// Spotlight's arrangement: a main tile
/// and a strip of up to [`MAX_THUMBS`] beside it, all with the grid's
/// gutter. The strip is sized for four, so the main tile keeps its size as
/// people come and go. Portrait is landscape transposed: the strip goes
/// below. Nobody else: the main video fills the canvas.
fn stage(others: usize, width: u16, height: u16) -> (Tile, Vec<Tile>) {
    if others == 0 {
        return ((0, 0, width, height), Vec::new());
    }
    let portrait = height > width;
    // Worked out on the landscape canvas (long × short), then swapped back.
    let (long, short) = (u32::from(width.max(height)), u32::from(width.min(height)));
    let gap = (long / 64) & !1;
    let slots = u32::try_from(MAX_THUMBS).unwrap_or(4);
    let sh0 = u32::from(even(short.saturating_sub(gap * (slots + 1)) / slots));
    let sw = u32::from(even(sh0 * 16 / 9));
    let sh = u32::from(even(sw * 9 / 16));
    let (aw, ah) = (long.saturating_sub(gap * 3 + sw), short.saturating_sub(gap * 2));
    let mw = u32::from(even(aw.min(ah * 16 / 9)));
    let mh = u32::from(even(mw * 9 / 16));
    let main = (gap, (short - mh) / 2, mw, mh);
    let count = u32::try_from(others.min(MAX_THUMBS)).unwrap_or(0);
    let y0 = short.saturating_sub(count * sh + (count - 1) * gap) / 2;
    let strip = (0..count).map(|i| (long - gap - sw, y0 + i * (sh + gap), sw, sh));
    let tile = |(x, y, w, h): (u32, u32, u32, u32)| if portrait { (even(y), even(x), even(h), even(w)) } else { (even(x), even(y), even(w), even(h)) };
    (tile(main), strip.map(tile).collect())
}

/// The picture: which videos are drawn, in draw order, with their tiles.
#[must_use]
pub fn arrange<T: Clone>(layout: &Layout, videos: &[Video<T>], max_tiles: usize, (width, height): (u16, u16)) -> Vec<(T, Tile)> {

    match layout {
        // Resolved by the caller; as a fallback, a grid.
        Layout::Grid | Layout::Scene => {
            let shown: Vec<&Video<T>> = videos.iter().take(max_tiles).collect();
            shown.iter().zip(grid(shown.len(), width, height)).map(|(v, t)| (v.track.clone(), t)).collect()
        }
        Layout::Spotlight { focus } => {
            let cameras: Vec<&Video<T>> = videos.iter().filter(|v| !v.screen).collect();
            let pool = if cameras.is_empty() { videos.iter().collect() } else { cameras };
            let Some(main) = focus.as_ref().and_then(|f| pool.iter().find(|v| &v.owner == f)).or_else(|| pool.iter().find(|v| v.host)).or_else(|| pool.first()).copied() else {
                return Vec::new();
            };
            let others: Vec<&Video<T>> = pool.iter().filter(|v| !std::ptr::eq(**v, main)).take(MAX_THUMBS).copied().collect();
            staged(main, &others, (width, height))
        }
        Layout::Screen => {
            let Some(screen) = videos.iter().find(|v| v.screen) else {
                return arrange(&Layout::Spotlight { focus: None }, videos, max_tiles, (width, height));
            };
            // The cameras, the presenter's first.
            let mut cameras: Vec<&Video<T>> = videos.iter().filter(|v| !v.screen).collect();
            cameras.sort_by_key(|v| v.owner != screen.owner);
            cameras.truncate(MAX_THUMBS);
            staged(screen, &cameras, (width, height))
        }
    }
}

fn staged<T: Clone>(main: &Video<T>, others: &[&Video<T>], (width, height): (u16, u16)) -> Vec<(T, Tile)> {
    let (big, strip) = stage(others.len(), width, height);
    std::iter::once((main.track.clone(), big)).chain(others.iter().zip(strip).map(|(v, t)| (v.track.clone(), t))).collect()
}

/// The layer a camera needs for a tile of this size on the canvas.
#[must_use]
pub fn tile_layer((_, _, w, h): Tile, (width, height): (u16, u16)) -> u8 {
    let share = (u32::from(w) * u32::from(h) * 16) / (u32::from(width).max(1) * u32::from(height).max(1));
    match share {
        // At least half the canvas: the top layer.
        8.. => u8::MAX,
        // About a fifth or more (a 2×2 grid's tile, with its gutter): the middle one.
        3..=7 => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(track: &str, owner: &str, screen: bool, host: bool) -> Video<String> {
        Video { track: track.into(), owner: owner.into(), screen, host }
    }

    #[test]
    fn grids_fit_the_canvas() {
        assert_eq!(grid(1, 1280, 720), [(0, 0, 1280, 720)]);
        // A 20 px gutter between and around tiles.
        assert_eq!(grid(2, 1280, 720), [(20, 188, 610, 342), (650, 188, 610, 342)]);
        assert_eq!(grid(4, 1280, 720), [(44, 20, 586, 330), (650, 20, 586, 330), (44, 370, 586, 330), (650, 370, 586, 330)]);
        let nine = grid(9, 1280, 720);
        assert_eq!((nine.len(), nine[0].2, nine[0].3), (9, 376, 212), "16:9, even");
        assert_eq!(nine[1].0 - (nine[0].0 + nine[0].2), 20, "the gutter");
        let three = grid(3, 1280, 720);
        assert_eq!(three[2], (346, 370, 586, 330), "the last row centred");
        assert!(nine.iter().all(|&(x, y, w, h)| x + w <= 1280 && y + h <= 720));
        let portrait = grid(2, 720, 1280);
        assert!(portrait.iter().all(|&(x, y, w, h)| x + w <= 720 && y + h <= 1280 && w < h), "{portrait:?}");
        assert_eq!(grid(0, 1280, 720), []);
    }

    #[test]
    fn spotlight_puts_the_focus_big_and_others_on_top_as_thumbnails() {
        let videos = [v("a", "guest", false, false), v("h", "host", false, true), v("s", "host", true, true), v("b", "guest2", false, false)];
        // No focus: the first host's camera; the screen share isn't a camera.
        let picture = arrange(&Layout::Spotlight { focus: None }, &videos, 9, (1280, 720));
        assert_eq!(picture.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["h", "a", "b"]);
        // Gutter 20; the strip sized for four (152 high), the main tile the rest.
        assert_eq!(picture[0].1, (20, 94, 948, 532));
        assert_eq!(picture[1].1, (988, 198, 272, 152));
        assert_eq!(picture[2].1, (988, 370, 272, 152));
        // Alone: the whole canvas.
        assert_eq!(arrange(&Layout::Spotlight { focus: None }, &videos[..1], 9, (1280, 720))[0].1, (0, 0, 1280, 720));
        // A focus that has a camera wins.
        let focused = arrange(&Layout::Spotlight { focus: Some("guest2".into()) }, &videos, 9, (1280, 720));
        assert_eq!(focused[0].0, "b");
        // Portrait: landscape transposed, the strip below.
        let tall = arrange(&Layout::Spotlight { focus: None }, &videos[..2], 9, (720, 1280));
        assert_eq!((tall[0].1, tall[1].1), ((94, 20, 532, 948), (284, 988, 152, 272)));
    }

    #[test]
    fn presentation_puts_the_screen_big_and_the_presenter_first_in_the_strip() {
        let videos = [v("h", "host", false, true), v("g", "guest", false, false), v("gs", "guest", true, false)];
        let picture = arrange(&Layout::Screen, &videos, 9, (1280, 720));
        let t = |id: &str, tile: Tile| (id.to_string(), tile);
        assert_eq!(picture, [t("gs", (20, 94, 948, 532)), t("g", (988, 198, 272, 152)), t("h", (988, 370, 272, 152))]);
        // No screen share: as spotlight.
        let none = arrange(&Layout::Screen, &videos[1..2], 9, (1280, 720));
        assert_eq!(none, [t("g", (0, 0, 1280, 720))]);
    }

    #[test]
    fn layers_follow_tile_size() {
        assert_eq!(tile_layer((0, 0, 1280, 720), (1280, 720)), u8::MAX);
        assert_eq!(tile_layer((0, 0, 640, 360), (1280, 720)), 1);
        assert_eq!(tile_layer((0, 0, 256, 144), (1280, 720)), 0);
        assert_eq!(Layout::parse("spotlight", Some("u".into())), Some(Layout::Spotlight { focus: Some("u".into()) }));
        assert_eq!(Layout::parse("solo", None), None);
    }

    #[test]
    fn scenes_read_the_state_value_and_fall_back_to_grid() {
        assert_eq!(scene(Some(r#"{"layout":"spotlight","focus":"ann"}"#)), Layout::Spotlight { focus: Some("ann".into()) });
        assert_eq!(scene(Some(r#"{"layout":"screen"}"#)), Layout::Screen);
        for bad in [None, Some("not json"), Some(r#"{"layout":"solo"}"#), Some(r#"{"layout":"scene"}"#), Some(r#""grid""#)] {
            assert_eq!(scene(bad), Layout::Grid, "{bad:?}");
        }
    }

    /// The shared fixture the TS client and the Flutter SDK also test
    /// against, so every stage draws what the composite draws.
    #[test]
    fn matches_the_shared_scene_fixture() {
        #[derive(serde::Deserialize)]
        struct Case {
            name: String,
            canvas: (u16, u16),
            scene: serde_json::Value,
            videos: Vec<V>,
            tiles: Vec<(String, u16, u16, u16, u16)>,
        }
        #[derive(serde::Deserialize)]
        struct V {
            id: String,
            owner: String,
            screen: bool,
            host: bool,
        }
        #[derive(serde::Deserialize)]
        struct Fixture {
            cases: Vec<Case>,
        }
        let fixture: Fixture = serde_json::from_str(include_str!("../../../../protocol/fixtures/scene-layouts.json")).unwrap();
        assert!(fixture.cases.len() >= 40);
        for case in fixture.cases {
            let layout = scene(Some(&case.scene.to_string()));
            let videos: Vec<Video<String>> = case.videos.into_iter().map(|v| Video { track: v.id, owner: v.owner, screen: v.screen, host: v.host }).collect();
            let got: Vec<(String, u16, u16, u16, u16)> = arrange(&layout, &videos, 9, case.canvas).into_iter().map(|(id, (x, y, w, h))| (id, x, y, w, h)).collect();
            assert_eq!(got, case.tiles, "{} on {:?}", case.name, case.canvas);
        }
    }
}