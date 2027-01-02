// console_io.rs
use std::collections::HashSet;
use std::io::IsTerminal;
use std::path::PathBuf;

use colored::{ColoredString, Colorize};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use eyre::Result;
use rustyline::completion::{Completer, Pair};
use rustyline::highlight::Highlighter;
use rustyline::hint::Hinter;
use rustyline::history::MemHistory;
use rustyline::validate::{ValidationContext, ValidationResult, Validator};
use rustyline::{Context, Editor, Helper};

pub fn keywords() -> Vec<&'static str> {
    vec!["stdout", "stdoutack", "stderr", "stderrack", "for", "!!"]
}

/// ===== 1) Trait: mirrors Scala ConsoleIO[F] exactly in semantics =====
pub trait ConsoleIO {
    fn read_line(&mut self) -> Result<String>;
    fn read_password(&mut self, prompt: &str) -> Result<String>;

    fn println_str(&mut self, s: &str) -> Result<()>;
    fn println_colored(&mut self, s: &ColoredString) -> Result<()>;

    /// Replace completion candidates with the given history set
    fn update_completion(&mut self, history: &HashSet<String>) -> Result<()>;

    fn close(&mut self) -> Result<()>;
}

/// Convenience overloads mirroring Scala's println overloading
pub trait ConsolePrintExt {
    fn println(&mut self, s: &str) -> Result<()>;
    fn printlnc(&mut self, s: &ColoredString) -> Result<()>;
}
impl<T: ConsoleIO + ?Sized> ConsolePrintExt for T {
    fn println(&mut self, s: &str) -> Result<()> { self.println_str(s) }
    fn printlnc(&mut self, s: &ColoredString) -> Result<()> { self.println_colored(s) }
}

/// ===== 2) NOP implementation (Scala: NOPConsoleIO[F]) =====
pub struct NopConsoleIO;
impl ConsoleIO for NopConsoleIO {
    fn read_line(&mut self) -> Result<String> { Ok(String::new()) }
    fn read_password(&mut self, _prompt: &str) -> Result<String> { Ok(String::new()) }
    fn println_str(&mut self, _s: &str) -> Result<()> { Ok(()) }
    fn println_colored(&mut self, _s: &ColoredString) -> Result<()> { Ok(()) }
    fn update_completion(&mut self, _history: &HashSet<String>) -> Result<()> { Ok(()) }
    fn close(&mut self) -> Result<()> { Ok(()) }
}

/// ===== 3) JLine-equivalent using rustyline =====xs
#[derive(Clone, Default)]
struct StringsHelper {
    // Fixed keywords (like ReplRuntime.keywords)
    keywords: Vec<String>,
}
impl StringsHelper {
    fn new(keywords: Vec<String>) -> Self { Self { keywords } }
    fn set_keywords(&mut self, words: Vec<String>) { self.keywords = words; }
}
impl Helper for StringsHelper {}
impl Highlighter for StringsHelper {}
impl Hinter for StringsHelper {
    type Hint = String;
}
impl Validator for StringsHelper {
    fn validate(&self, _: &mut ValidationContext) -> rustyline::Result<ValidationResult> {
        Ok(ValidationResult::Valid(None))
    }
}
impl Completer for StringsHelper {
    type Candidate = Pair;
    fn complete(
        &self,
        line: &str,
        pos: usize,
        _ctx: &Context<'_>,
    ) -> rustyline::Result<(usize, Vec<Pair>)> {
        let (start, stem) = current_token(line, pos);
        let mut out = Vec::new();
        for w in self.keywords.iter() {
            if w.starts_with(stem) {
                out.push(Pair {
                    display: w.clone(),
                    replacement: w.clone(),
                });
            }
        }
        Ok((start, out))
    }
}

fn current_token(line: &str, pos: usize) -> (usize, &str) {
    let bytes = line.as_bytes();
    let mut i = pos;
    while i > 0 && !bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    (i, &line[i..pos])
}

/// RustConsoleIO mimics:
/// - history enabled
/// - prompt colored only when `read_mode == true`
/// - StringsCompleter(history) replacement on update_completion
pub struct RustConsoleIO {
    rl: Editor<StringsHelper, MemHistory>,
    prompt: String, // e.g. "rholang $ "
}

impl RustConsoleIO {
    pub fn new(keywords: Vec<String>, prompt: impl Into<String>) -> Result<Self> {
        let mut rl: Editor<StringsHelper, MemHistory> =
            Editor::with_history(rustyline::Config::default(), MemHistory::new())?;
        rl.set_helper(Some(StringsHelper::new(keywords)));

        Ok(Self {
            rl,
            prompt: prompt.into(),
        })
    }

    #[inline]
    fn helper_mut(&mut self) -> &mut StringsHelper { self.rl.helper_mut().expect("helper is set") }
}

impl ConsoleIO for RustConsoleIO {
    fn read_line(&mut self) -> Result<String> {
        // Only print prompt in interactive mode (when stdin is a terminal)
        // This matches Scala behavior where prompt is only set when TerminalMode.readMode is true
        let p = if std::io::stdin().is_terminal() {
            self.prompt.green().to_string()
        } else {
            String::new() // No prompt in non-interactive mode
        };

        let line = self.rl.readline(&p)?;
        if !line.trim().is_empty() {
            self.rl.add_history_entry(line.as_str())?;
        }
        Ok(line)
    }

    fn read_password(&mut self, prompt: &str) -> Result<String> {
        // Equivalent to console.readLine(prompt, '*')
        // Prints the prompt and reads without echoing
        let pwd = rpassword::prompt_password(prompt)?;
        Ok(pwd)
    }

    fn println_str(&mut self, s: &str) -> Result<()> {
        println!("{s}");
        Ok(())
    }

    fn println_colored(&mut self, s: &ColoredString) -> Result<()> {
        println!("{s}");

        Ok(())
    }

    fn update_completion(&mut self, history: &HashSet<String>) -> Result<()> {
        // Replace completer contents like:
        //   console.getCompleters.foreach(remove); addCompleter(StringsCompleter(history))
        let mut words: Vec<String> = history.iter().cloned().collect();
        words.sort();
        self.helper_mut().set_keywords(words);
        Ok(())
    }

    fn close(&mut self) -> Result<()> {
        // Rustyline restores terminal modes automatically on drop.
        Ok(())
    }
}

/// Factory (like your `consoleIO[F: Sync]`)
pub fn console_io() -> Result<RustConsoleIO> {
    let ks: Vec<String> = keywords().into_iter().map(Into::into).collect();
    let inst = RustConsoleIO::new(ks, "rholang $ ")?;
    Ok(inst)
}

/// Decrypt key from file (equivalent to decryptKeyFromCon)
pub fn decrypt_key_from_file(
    encrypted_private_key_path: &PathBuf,
    console_io: &mut impl ConsoleIO,
) -> eyre::Result<PrivateKey> {
    let password = get_validator_password(console_io)?;
    let private_key = Secp256k1::parse_pem_file(encrypted_private_key_path, &password)?;
    Ok(private_key)
}

const F1R3NODE_VALIDATOR_PASSWORD_ENV_VAR: &str = "F1R3NODE_VALIDATOR_PASSWORD";

pub fn get_validator_password(console: &mut impl ConsoleIO) -> eyre::Result<String> {
    match std::env::var(F1R3NODE_VALIDATOR_PASSWORD_ENV_VAR) {
        Ok(password) if !password.is_empty() => Ok(password),
        _ => request_for_password(console),
    }
}

pub fn get_key_set_password(console: &mut impl ConsoleIO) -> Result<String, String> {
    key_set_password(
        std::env::var(F1R3NODE_VALIDATOR_PASSWORD_ENV_VAR).ok(),
        std::io::stdin().is_terminal(),
        || request_for_password(console).map_err(|error| error.to_string()),
    )
}

pub fn key_set_password(
    from_environment: Option<String>,
    terminal: bool,
    prompt: impl FnOnce() -> Result<String, String>,
) -> Result<String, String> {
    let password = match from_environment {
        Some(password) => password,
        None if terminal => prompt()?,
        None => {
            return Err(format!(
                "{F1R3NODE_VALIDATOR_PASSWORD_ENV_VAR} is not set and no terminal is attached"
            ))
        }
    };
    if password.is_empty() {
        return Err("the password of the key files is empty".to_string());
    }
    Ok(password)
}

pub fn request_for_password(console: &mut impl ConsoleIO) -> eyre::Result<String> {
    let prompt = format!(
        "Environment variable {F1R3NODE_VALIDATOR_PASSWORD_ENV_VAR} is not set, please enter password for keyfile.\n
        Password for keyfile: "
    );
    console.read_password(&prompt)
}

#[cfg(test)]
mod key_set_password_tests {
    use super::key_set_password;

    fn not_asked() -> Result<String, String> { panic!("the prompt is used") }

    #[test]
    fn the_password_of_the_environment_is_used_and_the_prompt_is_not() {
        for terminal in [true, false] {
            assert_eq!(
                key_set_password(Some("from-the-environment".to_string()), terminal, not_asked),
                Ok("from-the-environment".to_string())
            );
        }
    }

    #[test]
    fn an_empty_password_of_the_environment_is_refused_and_the_prompt_is_not_used() {
        for terminal in [true, false] {
            assert_eq!(
                key_set_password(Some(String::new()), terminal, not_asked),
                Err("the password of the key files is empty".to_string())
            );
        }
    }

    #[test]
    fn without_the_environment_a_terminal_gives_the_password() {
        assert_eq!(
            key_set_password(None, true, || Ok("from-the-prompt".to_string())),
            Ok("from-the-prompt".to_string())
        );
        assert_eq!(
            key_set_password(None, true, || Ok(String::new())),
            Err("the password of the key files is empty".to_string())
        );
        assert_eq!(
            key_set_password(None, true, || Err("the prompt failed".to_string())),
            Err("the prompt failed".to_string())
        );
    }

    #[test]
    fn without_the_environment_and_without_a_terminal_the_password_is_missing() {
        assert_eq!(
            key_set_password(None, false, not_asked),
            Err("F1R3NODE_VALIDATOR_PASSWORD is not set and no terminal is attached".to_string())
        );
    }
}
