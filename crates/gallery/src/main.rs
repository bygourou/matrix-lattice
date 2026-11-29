//! Dev gallery: lists every registered page and renders the selected one with a
//! fixture. No network.
//!
//! Usage: `gallery [--page <name>] [--fixture <name>] [--theme <name>]`
//!
//! `--theme` picks the active tokens (`light`, `dark`, `light-hc`, `dark-hc`; default
//! `light`), for the windowed gallery and the headless modes. `--dark` is `--theme dark`.
//! `--font-scale F` scales the text of the tokens (a factor, e.g. `1.5`, as the largest
//! Appearance size), so the layout can be checked at large text.
//!
//! Headless modes, for agents (no window, no network), need `--page`:
//! - `--dump [--script <file>] [--max-lines N]`: prints the widget tree, or the transcript of
//!   the script. `--max-lines` caps the nodes printed per tree (default 400, `0` for all);
//! - `--shot <path> [--script <file>]`: writes the page as an 800 px wide PNG, after the
//!   script (if any) has run on it.

mod fixtures {
    pub mod call;
    pub mod extras;
    pub mod screens;
    pub mod widgets;
}

mod pages {
    pub mod call;
    pub mod extras;
    pub mod reference;
    pub mod screens;
    pub mod widgets;
}

mod harness;
mod registry;

use std::path::PathBuf;

use anyhow::{Context as _, anyhow, bail};
use iced::widget::{button, column, container, row, text};
use iced::{Element, Length};
use registry::{Page, PageMsg, PageView};
use ui::theme::Tokens;

/// Gallery state: the registered pages, the selection and the built page.
struct Gallery {
    pages: Vec<Page>,
    /// Index into `pages` of the selected page.
    selected: Option<usize>,
    /// Index into the selected page's `fixtures`.
    fixture: usize,
    /// The selected page, built with the selected fixture.
    current: Option<Box<dyn PageView>>,
}

/// Gallery messages.
#[derive(Debug, Clone)]
enum Message {
    /// Select the page at this index.
    SelectPage(usize),
    /// Select the fixture at this index of the selected page.
    SelectFixture(usize),
    /// A message from the page's screen.
    Page(PageMsg),
}

impl Gallery {
    /// Starts with `start` = (page index, fixture index) selected, if any.
    fn new(pages: Vec<Page>, start: Option<(usize, usize)>) -> Self {
        let mut gallery = Self {
            pages,
            selected: None,
            fixture: 0,
            current: None,
        };
        if let Some((page, fixture)) = start {
            gallery.selected = Some(page);
            gallery.fixture = fixture;
            gallery.rebuild();
        }
        gallery
    }

    /// Rebuilds `current` from the selected page and fixture.
    fn rebuild(&mut self) {
        self.current = self.selected.and_then(|index| {
            let page = self.pages.get(index)?;
            let fixture = page.fixtures.get(self.fixture).copied().unwrap_or_default();
            Some((page.build)(fixture))
        });
    }
}

/// Applies a message to the gallery state. A page message is printed, applied to the page
/// and whatever the page logs is printed too.
fn update(state: &mut Gallery, message: Message) {
    match message {
        Message::SelectPage(index) => {
            state.selected = Some(index);
            state.fixture = 0;
            state.rebuild();
        }
        Message::SelectFixture(index) => {
            state.fixture = index;
            state.rebuild();
        }
        Message::Page(msg) => {
            println!("{}", msg.text);
            if let Some(current) = state.current.as_mut() {
                current.update(&msg);
                for line in current.take_log() {
                    println!("{line}");
                }
            }
        }
    }
}

/// Lays out the page list, the fixture buttons and the page view.
fn view(state: &Gallery) -> Element<'_, Message> {
    let list = column(state.pages.iter().enumerate().map(|(index, page)| {
        let label = if state.selected == Some(index) {
            format!("> {}", page.name)
        } else {
            page.name.to_string()
        };
        button(text(label))
            .on_press(Message::SelectPage(index))
            .width(Length::Fill)
            .into()
    }))
    .spacing(4)
    .width(200);

    let fixture_buttons: Vec<Element<'_, Message>> = state
        .selected
        .and_then(|index| state.pages.get(index))
        .into_iter()
        .flat_map(|page| {
            page.fixtures.iter().enumerate().map(|(index, name)| {
                button(text(*name))
                    .on_press(Message::SelectFixture(index))
                    .into()
            })
        })
        .collect();

    let page: Element<'_, Message> = match &state.current {
        Some(current) => current.view().map(Message::Page),
        None if state.pages.is_empty() => text("no pages registered yet").into(),
        None => text("select a page").into(),
    };

    let right = column![
        row(fixture_buttons).spacing(4),
        container(page).width(Length::Fill).height(Length::Fill),
    ]
    .spacing(8)
    .width(Length::Fill)
    .height(Length::Fill);

    row![list, right].spacing(16).padding(16).into()
}

const USAGE: &str = "usage: gallery [--page <name>] [--fixture <name>] \
[--theme light|dark|light-hc|dark-hc] [--dump [--max-lines N] | --shot <path>] [--script <file>] \
[--size WxH] [--font-scale F]";

/// The theme the gallery renders with: its tokens become the active ones, for the windowed
/// gallery and the headless modes alike.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ThemeArg {
    #[default]
    Light,
    Dark,
    LightHc,
    DarkHc,
}

impl ThemeArg {
    /// The theme called `name` on the command line, if any.
    fn parse(name: &str) -> Option<Self> {
        match name {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "light-hc" => Some(Self::LightHc),
            "dark-hc" => Some(Self::DarkHc),
            _ => None,
        }
    }

    /// The tokens of this theme.
    fn tokens(self) -> Tokens {
        match self {
            Self::Light => Tokens::light(),
            Self::Dark => Tokens::dark(),
            Self::LightHc => Tokens::light_hc(),
            Self::DarkHc => Tokens::dark_hc(),
        }
    }
}

/// Command-line options.
#[derive(Default)]
struct Cli {
    page: Option<String>,
    fixture: Option<String>,
    dump: bool,
    shot: Option<PathBuf>,
    theme: ThemeArg,
    script: Option<PathBuf>,
    /// The node cap of `--dump`; `None` is the default, `Some(0)` is no cap.
    max_lines: Option<usize>,
    /// `--size WxH`: the headless window size (default 800 wide, as tall as the content).
    size: Option<iced::Size>,
    /// `--font-scale F`: the text scale of the tokens (default 1.0).
    font_scale: Option<f32>,
}

/// Parses `WxH` (for example `1920x1080`) into a window size.
fn parse_size(value: &str) -> anyhow::Result<iced::Size> {
    let parsed = value.split_once('x').and_then(|(w, h)| {
        let width = w.parse::<u16>().ok()?;
        let height = h.parse::<u16>().ok()?;
        (width > 0 && height > 0).then(|| iced::Size::new(f32::from(width), f32::from(height)))
    });
    parsed.ok_or_else(|| anyhow!("--size needs WxH, got `{value}`"))
}

impl Cli {
    /// Parses the options of [`USAGE`].
    fn parse(mut args: impl Iterator<Item = String>) -> anyhow::Result<Self> {
        let mut cli = Self::default();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--page" => {
                    cli.page = Some(args.next().ok_or_else(|| anyhow!("--page needs a name"))?);
                }
                "--fixture" => {
                    cli.fixture = Some(
                        args.next()
                            .ok_or_else(|| anyhow!("--fixture needs a name"))?,
                    );
                }
                "--dump" => cli.dump = true,
                "--dark" => cli.theme = ThemeArg::Dark,
                "--theme" => {
                    let name = args.next().ok_or_else(|| anyhow!("--theme needs a name"))?;
                    cli.theme = ThemeArg::parse(&name).ok_or_else(|| {
                        anyhow!("unknown theme `{name}`; use light, dark, light-hc or dark-hc")
                    })?;
                }
                "--shot" => {
                    cli.shot = Some(PathBuf::from(
                        args.next().ok_or_else(|| anyhow!("--shot needs a path"))?,
                    ));
                }
                "--script" => {
                    cli.script = Some(PathBuf::from(
                        args.next()
                            .ok_or_else(|| anyhow!("--script needs a file"))?,
                    ));
                }
                "--size" => {
                    let value = args.next().ok_or_else(|| anyhow!("--size needs WxH"))?;
                    cli.size = Some(parse_size(&value)?);
                }
                "--font-scale" => {
                    let value = args
                        .next()
                        .ok_or_else(|| anyhow!("--font-scale needs a factor"))?;
                    let scale: f32 = value
                        .parse()
                        .ok()
                        .filter(|scale: &f32| scale.is_finite() && *scale > 0.0)
                        .ok_or_else(|| anyhow!("--font-scale needs a factor > 0, got `{value}`"))?;
                    cli.font_scale = Some(scale);
                }
                "--max-lines" => {
                    let value = args
                        .next()
                        .ok_or_else(|| anyhow!("--max-lines needs a number"))?;
                    let lines = value
                        .parse::<usize>()
                        .map_err(|_| anyhow!("--max-lines needs a whole number, got `{value}`"))?;
                    cli.max_lines = Some(lines);
                }
                other => bail!("unknown argument `{other}`; {USAGE}"),
            }
        }
        if cli.fixture.is_some() && cli.page.is_none() {
            bail!("--fixture needs --page");
        }
        let headless = cli.dump || cli.shot.is_some();
        if headless && cli.page.is_none() {
            bail!("--dump and --shot need --page");
        }
        if cli.dump && cli.shot.is_some() {
            bail!("--dump and --shot are exclusive");
        }
        if cli.script.is_some() && !(cli.dump || cli.shot.is_some()) {
            bail!("--script needs --dump or --shot");
        }
        if cli.max_lines.is_some() && !cli.dump {
            bail!("--max-lines needs --dump");
        }
        Ok(cli)
    }
}

/// Resolves `--page` and `--fixture` to indices. An unknown page prints the
/// registered page names to stderr and fails.
fn resolve(pages: &[Page], name: &str, fixture: Option<&str>) -> anyhow::Result<(usize, usize)> {
    let unknown = || {
        if pages.is_empty() {
            eprintln!("no pages registered yet");
        } else {
            eprintln!("registered pages:");
            for page in pages {
                eprintln!("  {}", page.name);
            }
        }
        anyhow!("unknown page `{name}`")
    };
    let (index, page) = pages
        .iter()
        .enumerate()
        .find(|(_, candidate)| candidate.name == name)
        .ok_or_else(unknown)?;
    let fixture_index = match fixture {
        None => 0,
        Some(wanted) => page
            .fixtures
            .iter()
            .position(|candidate| *candidate == wanted)
            .ok_or_else(|| {
                anyhow!(
                    "unknown fixture `{wanted}` for page `{name}`; fixtures: {}",
                    page.fixtures.join(", ")
                )
            })?,
    };
    Ok((index, fixture_index))
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse(std::env::args().skip(1))?;
    let tokens = cli.theme.tokens();
    ui::theme::set_active(match cli.font_scale {
        Some(scale) => tokens.scaled(scale),
        None => tokens,
    });
    if let Some(size) = cli.size {
        harness::set_window(size);
    }
    let pages = registry::all();
    let start = match &cli.page {
        None => None,
        Some(name) => Some(resolve(&pages, name, cli.fixture.as_deref())?),
    };

    if cli.dump || cli.shot.is_some() {
        let (index, fixture) = start.ok_or_else(|| anyhow!("--dump and --shot need --page"))?;
        let page = &pages[index];
        let mut built = (page.build)(page.fixtures.get(fixture).copied().unwrap_or_default());
        let script = cli
            .script
            .as_ref()
            .map(|path| {
                std::fs::read_to_string(path)
                    .with_context(|| format!("reading script {}", path.display()))
            })
            .transpose()?;
        match &cli.shot {
            Some(path) => {
                match script.as_deref() {
                    Some(text) => harness::shot_scripted(built.as_mut(), text, path)?,
                    None => harness::shot(built.as_ref(), path)?,
                }
                println!("{}", path.display());
            }
            None => {
                let max_lines = cli.max_lines.unwrap_or(harness::DEFAULT_MAX_LINES);
                print!(
                    "{}",
                    harness::transcript_capped(built.as_mut(), script.as_deref(), max_lines)?
                );
            }
        }
        return Ok(());
    }

    let mut app = iced::application(move || Gallery::new(pages.clone(), start), update, view)
        .title(|_: &Gallery| format!("{} gallery", brand::APP_NAME))
        .theme(|_: &Gallery| ui::theme::active_iced_theme())
        .default_font(ui::theme::fonts::SANS);
    for bytes in ui::theme::fonts::bundled() {
        app = app.font(bytes);
    }
    app.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Cli, ThemeArg};

    fn parse(args: &[&str]) -> Result<Cli, String> {
        Cli::parse(args.iter().map(|arg| arg.to_string())).map_err(|error| error.to_string())
    }

    #[test]
    fn refused_combinations_name_the_problem() {
        let cases: &[(&[&str], &str)] = &[
            (&["--fixture", "short"], "--fixture needs --page"),
            (&["--fixture"], "--fixture needs a name"),
            (&["--page"], "--page needs a name"),
            (&["--dump"], "--dump and --shot need --page"),
            (&["--shot", "out.png"], "--dump and --shot need --page"),
            (&["--page", "a", "--shot"], "--shot needs a path"),
            (&["--page", "a", "--script"], "--script needs a file"),
            (
                &["--page", "a", "--dump", "--shot", "out.png"],
                "--dump and --shot are exclusive",
            ),
            (
                &["--page", "a", "--script", "s.txt"],
                "--script needs --dump or --shot",
            ),
            (&["--page", "a", "--theme"], "--theme needs a name"),
            (
                &["--page", "a", "--theme", "sepia"],
                "unknown theme `sepia`",
            ),
            (&["--page", "a", "--frob"], "unknown argument `--frob`"),
            (
                &["--page", "a", "--dump", "--max-lines"],
                "--max-lines needs a number",
            ),
            (
                &["--page", "a", "--dump", "--max-lines", "many"],
                "--max-lines needs a whole number, got `many`",
            ),
            (
                &["--page", "a", "--max-lines", "5"],
                "--max-lines needs --dump",
            ),
        ];
        for (args, wanted) in cases {
            let Err(error) = parse(args) else {
                panic!("accepted {args:?}");
            };
            assert!(error.contains(wanted), "{args:?}: {error}");
        }
    }

    #[test]
    fn accepts_headless_modes() {
        let Ok(dump) = parse(&["--page", "a", "--dump", "--script", "s.txt"]) else {
            panic!("dump with script refused");
        };
        assert!(dump.dump && dump.shot.is_none());
        assert_eq!(dump.script, Some(PathBuf::from("s.txt")));

        let Ok(shot) = parse(&["--page", "a", "--fixture", "b", "--shot", "x.png", "--dark"])
        else {
            panic!("shot refused");
        };
        assert_eq!(shot.theme, ThemeArg::Dark);
        assert!(!shot.dump);
        assert_eq!(shot.shot, Some(PathBuf::from("x.png")));
        assert_eq!(shot.fixture.as_deref(), Some("b"));
        let Ok(scripted) = parse(&["--page", "a", "--shot", "x.png", "--script", "s.txt"]) else {
            panic!("scripted shot refused");
        };
        assert_eq!(scripted.script, Some(PathBuf::from("s.txt")));
    }

    #[test]
    fn max_lines_is_optional_and_zero_means_no_cap() {
        let Ok(default) = parse(&["--page", "a", "--dump"]) else {
            panic!("dump refused");
        };
        assert_eq!(default.max_lines, None);

        let Ok(capped) = parse(&["--page", "a", "--dump", "--max-lines", "25"]) else {
            panic!("capped dump refused");
        };
        assert_eq!(capped.max_lines, Some(25));

        let Ok(uncapped) = parse(&["--page", "a", "--dump", "--max-lines", "0"]) else {
            panic!("uncapped dump refused");
        };
        assert_eq!(uncapped.max_lines, Some(0));
    }

    #[test]
    fn font_scale_takes_a_positive_factor() {
        let cli = parse(&["--page", "a", "--font-scale", "1.5"]).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(cli.font_scale, Some(1.5));
        assert!(parse(&["--page", "a", "--font-scale", "0"]).is_err());
        assert!(parse(&["--page", "a", "--font-scale", "big"]).is_err());
    }

    #[test]
    fn theme_option_and_dark_alias_pick_the_theme() {
        let cases: &[(&[&str], ThemeArg)] = &[
            (&["--page", "a", "--theme", "dark-hc"], ThemeArg::DarkHc),
            (&["--page", "a", "--theme", "light-hc"], ThemeArg::LightHc),
            (&["--page", "a", "--dark"], ThemeArg::Dark),
            (
                &["--page", "a", "--theme", "light", "--dark"],
                ThemeArg::Dark,
            ),
        ];
        for (args, wanted) in cases {
            let Ok(cli) = parse(args) else {
                panic!("refused {args:?}");
            };
            assert_eq!(cli.theme, *wanted, "{args:?}");
        }
    }
}
