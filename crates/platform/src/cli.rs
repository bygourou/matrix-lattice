//! Command-line arguments (`--profile`, `--profile-dir`, `--hidden`, deep links).

use std::path::PathBuf;

/// Parsed command-line arguments. Unknown arguments are ignored.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CliArgs {
    /// Name of an alternate profile (`--profile <name>`), see `paths::for_profile`.
    pub profile: Option<String>,
    /// Explicit data directory (`--profile-dir <path>`).
    pub profile_dir: Option<PathBuf>,
    /// Start hidden in the tray (`--hidden`).
    pub start_hidden: bool,
    /// Deep links passed as arguments (`matrix:` or app scheme / app ID URLs).
    pub deep_links: Vec<String>,
}

/// Parses the arguments without the program name.
pub fn parse(args: impl IntoIterator<Item = String>) -> CliArgs {
    let mut out = CliArgs::default();
    let mut args = args.into_iter().peekable();
    while let Some(arg) = args.next() {
        if let Some(name) = arg.strip_prefix("--profile=") {
            out.profile = Some(name.to_owned());
        } else if arg == "--profile" {
            out.profile = take_value(&mut args);
        } else if arg == "--profile-dir" {
            out.profile_dir = take_value(&mut args).map(PathBuf::from);
        } else if arg == "--hidden" {
            out.start_hidden = true;
        } else if is_deep_link(&arg) {
            out.deep_links.push(arg);
        }
    }
    out
}

/// True for `matrix:` links and for the app scheme or app ID URLs. The scheme is
/// matched case-insensitively, as URL schemes are.
fn is_deep_link(arg: &str) -> bool {
    let Some((scheme, _)) = arg.split_once(':') else {
        return false;
    };
    ["matrix", brand::APP_SCHEME, brand::APP_ID]
        .iter()
        .any(|known| scheme.eq_ignore_ascii_case(known))
}

/// Takes the value following an option. A following `--flag` is not a value.
fn take_value(args: &mut std::iter::Peekable<impl Iterator<Item = String>>) -> Option<String> {
    match args.peek() {
        Some(next) if !next.starts_with("--") => args.next(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parse_profile_equals_form() {
        let parsed = parse(args(&["--profile=work", "--hidden"]));
        assert_eq!(parsed.profile.as_deref(), Some("work"));
        assert!(parsed.start_hidden);
    }

    #[test]
    fn parse_profile_space_form_and_profile_dir() {
        let parsed = parse(args(&["--profile", "work", "--profile-dir", "/tmp/x"]));
        assert_eq!(parsed.profile.as_deref(), Some("work"));
        assert_eq!(parsed.profile_dir, Some(PathBuf::from("/tmp/x")));
    }

    #[test]
    fn parse_missing_profile_value() {
        assert_eq!(parse(args(&["--profile"])).profile, None);
        assert_eq!(parse(args(&["--profile", "--hidden"])).profile, None);
    }

    #[test]
    fn parse_deep_link_scheme_is_case_insensitive() {
        let parsed = parse(args(&[
            "MATRIX:roomid/!a:example.org",
            "Lattice:/callback?code=1",
            "IO.GITHUB.BYGOUROU.LATTICE:/callback?code=2",
            "https://example.org",
        ]));
        assert_eq!(
            parsed.deep_links,
            vec![
                "MATRIX:roomid/!a:example.org",
                "Lattice:/callback?code=1",
                "IO.GITHUB.BYGOUROU.LATTICE:/callback?code=2",
            ]
        );
    }

    #[test]
    fn parse_collects_deep_links() {
        let parsed = parse(args(&[
            "matrix:roomid/!a:example.org",
            "--unknown",
            "lattice:/callback?code=1",
            "io.github.bygourou.lattice:/callback?code=2",
            "readme.txt",
        ]));
        assert_eq!(
            parsed.deep_links,
            vec![
                "matrix:roomid/!a:example.org",
                "lattice:/callback?code=1",
                "io.github.bygourou.lattice:/callback?code=2",
            ]
        );
    }
}
