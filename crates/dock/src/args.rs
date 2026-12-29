//! What the dock was asked to do on the command line.

use std::path::PathBuf;

use dock_core::config::Hover;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args {
    /// Bend the wallpaper only, whatever the settings say.
    pub wallpaper: bool,
    /// Leave the taskbar of Windows where it is.
    pub keep_taskbar: bool,
    /// Only windows of this process make the dock hide, whatever else is open.
    pub test_windows: Option<u32>,
    /// Run beside the dock in use: other names, other settings, and no taskbar.
    pub test_copy: bool,
    /// Look for a newer version than this one. A copy for tests does not look otherwise.
    pub as_version: Option<String>,
    /// Use this hover effect whatever the settings say.
    pub hover: Option<Hover>,
    /// End by itself after this many seconds.
    pub seconds: Option<u32>,
    /// The drop runs to and fro by itself, for measuring.
    pub demo: bool,
    /// Measure, and write the numbers to this file at the end.
    pub stats: Option<PathBuf>,
}

pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut out = Args::default();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        let wrong = |value: &str| format!("{arg} does not know \"{value}\"");
        let number = |value: String| value.parse().map_err(|_| wrong(&value));
        match arg.as_str() {
            // For the guard, which gets the same options.
            "--no-restart" => {}
            "--keep-taskbar" => out.keep_taskbar = true,
            "--test-copy" => (out.test_copy, out.keep_taskbar) = (true, true),
            "--demo" => out.demo = true,
            "--test-windows" => out.test_windows = Some(value().and_then(number)?),
            "--seconds" => out.seconds = Some(value().and_then(number)?),
            "--stats" => out.stats = Some(value()?.into()),
            "--as-version" => out.as_version = Some(value()?),
            "--hover" => out.hover = Some(value().and_then(|name| Hover::named(&name).ok_or(wrong(&name)))?),
            "--glass" => {
                out.wallpaper = match value()?.as_str() {
                    "live" => false,
                    "wallpaper" => true,
                    other => return Err(wrong(other)),
                }
            }
            _ => return Err(format!("unknown option {arg}")),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Args, String> {
        parse(line.split_whitespace().map(String::from))
    }

    #[test]
    fn every_option_does_what_it_says() {
        assert_eq!(read(""), Ok(Args::default()));
        let line = "--glass wallpaper --keep-taskbar --test-windows 12 --hover zoom --seconds 9 --demo \
                    --stats a.json --as-version 1.0.5 --no-restart";
        let all = Args {
            wallpaper: true,
            keep_taskbar: true,
            test_windows: Some(12),
            test_copy: false,
            as_version: Some("1.0.5".into()),
            hover: Some(Hover::Zoom),
            seconds: Some(9),
            demo: true,
            stats: Some("a.json".into()),
        };
        assert_eq!(read(line), Ok(all));
        assert_eq!(read("--glass live"), Ok(Args::default()));
    }

    #[test]
    fn a_test_copy_never_touches_the_taskbar() {
        assert!(!read("").unwrap().keep_taskbar);
        assert!(read("--test-copy").unwrap().keep_taskbar);
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        for line in
            ["--wat", "--seconds", "--seconds x", "--seconds -1", "--glass", "--glass red", "--hover x", "--stats"]
        {
            assert!(read(line).is_err(), "{line}");
        }
    }
}
