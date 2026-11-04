//! Dev gallery: lists every registered page and renders the selected one with a
//! fixture. No network.
//!
//! Usage: `gallery [--page <name>] [--fixture <name>]`

mod fixtures {
    pub mod call;
    pub mod extras;
    pub mod screens;
    pub mod widgets;
}

mod pages {
    pub mod call;
    pub mod extras;
    pub mod screens;
    pub mod widgets;
}

mod registry;

use anyhow::{anyhow, bail};
use iced::widget::{button, column, container, row, text};
use iced::{Element, Length};
use registry::{Page, PageView};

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
    /// A message from the page's screen, as text.
    Page(String),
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

/// Applies a message to the gallery state.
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
        Message::Page(text) => println!("{text}"),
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

/// Command-line options.
#[derive(Default)]
struct Cli {
    page: Option<String>,
    fixture: Option<String>,
}

impl Cli {
    /// Parses `--page <name>` and `--fixture <name>`.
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
                other => bail!(
                    "unknown argument `{other}`; usage: gallery [--page <name>] [--fixture <name>]"
                ),
            }
        }
        if cli.fixture.is_some() && cli.page.is_none() {
            bail!("--fixture needs --page");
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
    let pages = registry::all();
    let start = match &cli.page {
        None => None,
        Some(name) => Some(resolve(&pages, name, cli.fixture.as_deref())?),
    };

    iced::application(move || Gallery::new(pages.clone(), start), update, view)
        .title(|_: &Gallery| format!("{} gallery", brand::APP_NAME))
        .run()?;
    Ok(())
}
