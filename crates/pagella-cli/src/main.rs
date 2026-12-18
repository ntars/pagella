//! The `pagella` command-line binary — M0 skeleton.

mod error;
mod help;

use std::env;
use std::process::ExitCode;

use error::{CliError, EXIT_SUCCESS};
use help::{command_help, find_command, top_level_help};

/// True source of the version number: the workspace package version.
const VERSION: &str = env!("CARGO_PKG_VERSION");

enum OutputMode {
    Human,
    Json,
    Pretty,
}

fn run_bench(args: &[String]) -> Result<u8, CliError> {
    let mut suite: Option<String> = None;
    let mut mode = OutputMode::Human;
    let mut list = false;
    let mut index = 0usize;

    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--list" => {
                list = true;
                index += 1;
            }
            "--json" => {
                mode = OutputMode::Json;
                index += 1;
            }
            "--pretty" => {
                mode = OutputMode::Pretty;
                index += 1;
            }
            "--suite" => {
                let value = args.get(index + 1).ok_or_else(|| {
                    CliError::Usage("option `--suite` requires a value".to_owned())
                })?;
                suite = Some(value.clone());
                index += 2;
            }
            other if other.starts_with("--suite=") => {
                suite = Some(other["--suite=".len()..].to_owned());
                index += 1;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "unexpected argument `{other}` for `bench`"
                )));
            }
        }
    }

    if list {
        for name in pagella_bench::suite_names() {
            println!("{name}");
        }
        return Ok(EXIT_SUCCESS);
    }

    let suite =
        suite.ok_or_else(|| CliError::Usage("`bench` requires `--suite <name>`".to_owned()))?;
    let report =
        pagella_bench::run_suite(&suite).map_err(|error| CliError::Usage(error.to_string()))?;

    match mode {
        OutputMode::Human => print!("{}", report.to_human()),
        OutputMode::Json => println!("{}", report.to_json_string()),
        OutputMode::Pretty => println!("{}", report.to_pretty_json()),
    }
    if report.cases.iter().all(|case| case.passed) {
        Ok(EXIT_SUCCESS)
    } else {
        Err(CliError::Validation(
            "benchmark suite reported failing cases".to_owned(),
        ))
    }
}

fn run(args: &[String]) -> Result<u8, CliError> {
    let Some(first) = args.first() else {
        print!("{}", top_level_help(VERSION));
        return Ok(EXIT_SUCCESS);
    };

    match first.as_str() {
        "--version" | "-V" => {
            println!("pagella {VERSION}");
            Ok(EXIT_SUCCESS)
        }
        "--help" | "-h" => {
            print!("{}", top_level_help(VERSION));
            Ok(EXIT_SUCCESS)
        }
        "help" => {
            if let Some(name) = args.get(1) {
                let spec = find_command(name)
                    .ok_or_else(|| CliError::Usage(format!("unknown command `{name}`")))?;
                print!("{}", command_help(spec));
            } else {
                print!("{}", top_level_help(VERSION));
            }
            Ok(EXIT_SUCCESS)
        }
        name => {
            let spec = find_command(name)
                .ok_or_else(|| CliError::Usage(format!("unknown command `{name}`")))?;
            let rest = &args[1..];
            if rest.iter().any(|arg| arg == "--help" || arg == "-h") {
                print!("{}", command_help(spec));
                return Ok(EXIT_SUCCESS);
            }
            if name == "bench" {
                return run_bench(rest);
            }
            Err(CliError::Runtime(format!(
                "`{name}` is not implemented yet (planned for {}); this build ships the M0 skeleton",
                spec.milestone
            )))
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("error: {error}");
            if matches!(error, CliError::Usage(_)) {
                eprintln!();
                eprint!("{}", top_level_help(VERSION));
            }
            ExitCode::from(error.code())
        }
    }
}
