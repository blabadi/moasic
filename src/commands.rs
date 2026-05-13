use crate::layout::SplitAxis;

#[derive(Debug, Clone)]
pub enum AppCommand {
    Split(SplitAxis),
    ClosePane,
    FocusNext,
    FocusPaneNumber(usize),
    NewSession,
    NextSession,
    PrevSession,
    RenameSession(String),
    Quit,
}

pub fn parse_command(input: &str) -> Result<AppCommand, String> {
    let mut parts = input.split_whitespace();
    let cmd = parts
        .next()
        .ok_or_else(|| "Empty command".to_string())?
        .to_ascii_lowercase();

    if let Ok(pane_number) = cmd.parse::<usize>() {
        if pane_number == 0 {
            return Err("Pane number must be >= 1".to_string());
        }
        if parts.next().is_some() {
            return Err("Usage: <pane-number>".to_string());
        }
        return Ok(AppCommand::FocusPaneNumber(pane_number));
    }

    let args = parts.collect::<Vec<_>>();

    match cmd.as_str() {
        "vsplit" | "split-v" | "split-vertical" => {
            if !args.is_empty() {
                Err("Usage: vsplit".to_string())
            } else {
                Ok(AppCommand::Split(SplitAxis::Vertical))
            }
        }
        "hsplit" | "split-h" | "split-horizontal" => {
            if !args.is_empty() {
                Err("Usage: hsplit".to_string())
            } else {
                Ok(AppCommand::Split(SplitAxis::Horizontal))
            }
        }
        "close" | "close-pane" => {
            if !args.is_empty() {
                Err("Usage: close".to_string())
            } else {
                Ok(AppCommand::ClosePane)
            }
        }
        "next" | "focus-next" => {
            if !args.is_empty() {
                Err("Usage: next".to_string())
            } else {
                Ok(AppCommand::FocusNext)
            }
        }
        "new" | "new-session" => {
            if !args.is_empty() {
                Err("Usage: new".to_string())
            } else {
                Ok(AppCommand::NewSession)
            }
        }
        "snext" | "next-session" => {
            if !args.is_empty() {
                Err("Usage: snext".to_string())
            } else {
                Ok(AppCommand::NextSession)
            }
        }
        "sprev" | "prev-session" => {
            if !args.is_empty() {
                Err("Usage: sprev".to_string())
            } else {
                Ok(AppCommand::PrevSession)
            }
        }
        "rename" | "rename-session" => {
            let name = args.join(" ");
            if name.is_empty() {
                Err("Usage: rename <name>".to_string())
            } else {
                Ok(AppCommand::RenameSession(name))
            }
        }
        "q" | "quit" | "exit" => {
            if !args.is_empty() {
                Err("Usage: q".to_string())
            } else {
                Ok(AppCommand::Quit)
            }
        }
        _ => Err(format!("Unknown command: {cmd}")),
    }
}

pub fn command_help() -> &'static str {
    "vsplit | hsplit | close | next | <pane-number> | new | snext | sprev | rename <name> | q"
}

#[cfg(test)]
mod tests {
    use super::{AppCommand, parse_command};
    use crate::layout::SplitAxis;

    #[test]
    fn parses_split_commands() {
        let split_v = parse_command("vsplit").expect("vsplit should parse");
        let split_h = parse_command("hsplit").expect("hsplit should parse");
        assert!(matches!(split_v, AppCommand::Split(SplitAxis::Vertical)));
        assert!(matches!(split_h, AppCommand::Split(SplitAxis::Horizontal)));
    }

    #[test]
    fn parses_rename_with_spaces() {
        let cmd = parse_command("rename backend workers").expect("rename should parse with a name");
        match cmd {
            AppCommand::RenameSession(name) => assert_eq!(name, "backend workers"),
            _ => panic!("Expected rename-session command"),
        }
    }

    #[test]
    fn parses_next_alias() {
        let cmd = parse_command("next").expect("next should parse");
        assert!(matches!(cmd, AppCommand::FocusNext));
    }

    #[test]
    fn parses_numeric_pane_focus() {
        let cmd = parse_command("3").expect("numeric pane command should parse");
        assert!(matches!(cmd, AppCommand::FocusPaneNumber(3)));
    }

    #[test]
    fn parses_aliases_case_insensitively() {
        assert!(matches!(
            parse_command("SPLIT-V").expect("split-v should parse"),
            AppCommand::Split(SplitAxis::Vertical)
        ));
        assert!(matches!(
            parse_command("split-horizontal").expect("split-horizontal should parse"),
            AppCommand::Split(SplitAxis::Horizontal)
        ));
        assert!(matches!(
            parse_command("close-pane").expect("close-pane should parse"),
            AppCommand::ClosePane
        ));
        assert!(matches!(
            parse_command("focus-next").expect("focus-next should parse"),
            AppCommand::FocusNext
        ));
        assert!(matches!(
            parse_command("new-session").expect("new-session should parse"),
            AppCommand::NewSession
        ));
        assert!(matches!(
            parse_command("next-session").expect("next-session should parse"),
            AppCommand::NextSession
        ));
        assert!(matches!(
            parse_command("prev-session").expect("prev-session should parse"),
            AppCommand::PrevSession
        ));
        assert!(matches!(
            parse_command("EXIT").expect("exit should parse"),
            AppCommand::Quit
        ));
    }

    #[test]
    fn rejects_empty_and_invalid_numeric_commands() {
        assert!(parse_command("").is_err());
        assert!(parse_command("   ").is_err());
        assert!(
            parse_command("0")
                .expect_err("pane 0 should be rejected")
                .contains(">= 1")
        );
        assert!(
            parse_command("2 trailing")
                .expect_err("numeric command with trailing args should fail")
                .contains("Usage")
        );
    }

    #[test]
    fn rename_requires_name() {
        assert!(
            parse_command("rename")
                .expect_err("rename without name should fail")
                .contains("Usage: rename <name>")
        );
    }

    #[test]
    fn rejects_trailing_arguments_for_fixed_arity_commands() {
        for cmd in [
            "vsplit now",
            "hsplit now",
            "close now",
            "next now",
            "new now",
            "snext now",
            "sprev now",
            "q now",
        ] {
            assert!(
                parse_command(cmd).is_err(),
                "expected command `{cmd}` with trailing args to fail"
            );
        }
    }
}
