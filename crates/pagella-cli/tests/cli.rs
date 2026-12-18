//! Integration tests for the `pagella` binary contract.

use std::process::{Command, Output};

use serde_json::Value;

fn pagella(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pagella"))
        .args(args)
        .output()
        .expect("pagella binary runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn version_prints_true_source() {
    let output = pagella(&["--version"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stdout(&output),
        format!("pagella {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn top_level_help_lists_commands() {
    let output = pagella(&["--help"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    for command in [
        "render", "convert", "ocr", "edit", "sign", "validate", "merge", "split", "models",
        "bench", "serve",
    ] {
        assert!(text.contains(command), "help missing `{command}`:\n{text}");
    }
}

#[test]
fn no_args_prints_help() {
    let output = pagella(&[]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("USAGE:"));
}

#[test]
fn every_subcommand_has_help() {
    for command in [
        "render", "convert", "ocr", "edit", "sign", "validate", "merge", "split", "models",
        "bench", "serve",
    ] {
        let output = pagella(&[command, "--help"]);
        assert_eq!(output.status.code(), Some(0), "`{command} --help`");
        assert!(
            stdout(&output).contains("USAGE:"),
            "`{command} --help` missing usage"
        );
    }
}

#[test]
fn bench_smoke_json_is_valid() {
    let output = pagella(&["bench", "--suite", "smoke", "--json"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert_eq!(text.lines().count(), 1, "compact JSON is one line");
    let value: Value = serde_json::from_str(&text).expect("valid JSON");
    assert_eq!(value["schema"], "pagella.bench/v1");
    assert_eq!(value["suite"], "smoke");
    assert_eq!(value["tool"]["name"], "pagella");
    assert_eq!(value["tool"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(value["machine"]["os"].is_string());
    assert!(value["machine"]["arch"].is_string());
    assert!(value["started_at"].is_string());
    let cases = value["cases"].as_array().expect("cases array");
    assert!(!cases.is_empty());
    assert!(cases.iter().all(|case| case["passed"] == true));
    let metrics = value["metrics"].as_array().expect("metrics array");
    assert!(metrics.iter().any(|metric| metric["name"] == "pass_rate"));
}

#[test]
fn bench_pretty_json_is_valid() {
    let output = pagella(&["bench", "--suite", "smoke", "--pretty"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(text.contains('\n'));
    let value: Value = serde_json::from_str(&text).expect("valid pretty JSON");
    assert_eq!(value["suite"], "smoke");
}

#[test]
fn bench_human_output_works() {
    let output = pagella(&["bench", "--suite", "smoke"]);
    assert_eq!(output.status.code(), Some(0));
    let text = stdout(&output);
    assert!(text.contains("pagella bench — suite smoke"));
    assert!(text.contains("metrics:"));
}

#[test]
fn bench_list_names_suites() {
    let output = pagella(&["bench", "--list"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("smoke"));
}

#[test]
fn bench_missing_suite_is_usage_error() {
    let output = pagella(&["bench", "--json"]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn bench_unknown_suite_is_usage_error() {
    let output = pagella(&["bench", "--suite", "does-not-exist", "--json"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stdout(&output).is_empty());
}

#[test]
fn unimplemented_command_is_runtime_error() {
    let output = pagella(&["render", "in.pdf", "-o", "out"]);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn unknown_command_is_usage_error() {
    let output = pagella(&["frobnicate"]);
    assert_eq!(output.status.code(), Some(2));
}
