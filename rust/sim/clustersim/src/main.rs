use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use clustersim::blocklog::{Reader, Writer};
use clustersim::check::Checker;
use clustersim::config::{Config, PRESETS};

const USAGE: &str = "usage:
  clustersim generate (--preset NAME | --config FILE) [--seed N] [--days D] --out FILE.blocks
  clustersim config --preset NAME
  clustersim check FILE.blocks
presets: tiny, small, medium, large";

struct Arguments {
    preset: Option<String>,
    config: Option<PathBuf>,
    seed: Option<u64>,
    days: Option<f64>,
    out: Option<PathBuf>,
}

fn arguments(mut words: impl Iterator<Item = String>) -> Result<Arguments, String> {
    let mut arguments = Arguments {
        preset: None,
        config: None,
        seed: None,
        days: None,
        out: None,
    };
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or(format!("{word} takes a value"));
        match word.as_str() {
            "--preset" => arguments.preset = Some(value()?),
            "--config" => arguments.config = Some(value()?.into()),
            "--seed" => {
                arguments.seed = Some(value()?.parse().map_err(|_| "--seed takes a number")?);
            }
            "--days" => {
                arguments.days = Some(value()?.parse().map_err(|_| "--days takes a number")?);
            }
            "--out" => arguments.out = Some(value()?.into()),
            _ => return Err(format!("{word} is not an argument")),
        }
    }
    Ok(arguments)
}

fn config(arguments: &Arguments) -> Result<Config, String> {
    let mut config = match (&arguments.preset, &arguments.config) {
        (Some(name), None) => {
            Config::preset(name).ok_or(format!("{name} is not a preset: {}", PRESETS.join(", ")))?
        }
        (None, Some(path)) => {
            let text = std::fs::read_to_string(path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?
        }
        _ => return Err("give --preset or --config".into()),
    };
    if let Some(seed) = arguments.seed {
        config.seed = seed;
    }
    if let Some(days) = arguments.days {
        config.days = days;
    }
    config.check()?;
    Ok(config)
}

fn generate(arguments: &Arguments) -> Result<(), String> {
    let config = config(arguments)?;
    let out = arguments.out.as_ref().ok_or("give --out")?;
    let mut writer = Writer::create(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let mut checker = Checker::new();
    let mut failure = None;
    let started = Instant::now();
    let outcome = clustersim::run(&config, &mut |block| {
        let before = writer.bytes;
        writer.write(&block)?;
        if failure.is_none()
            && let Err(reason) = checker.block(&block, writer.bytes - before)
        {
            failure = Some(reason);
        }
        Ok(())
    })
    .map_err(|error| format!("{}: {error}", out.display()))?;
    let bytes = writer
        .finish()
        .map_err(|error| format!("{}: {error}", out.display()))?;
    if let Some(reason) = failure {
        panic!("the simulator wrote a log that breaks its rules: {reason}");
    }
    print!("{}", checker.summary.text());
    println!("file: {:.1} MB", bytes as f64 / 1e6);
    println!("blocks written: {}", outcome.blocks);
    println!("generated in {:.1} s", started.elapsed().as_secs_f64());
    Ok(())
}

fn check(path: &str) -> Result<(), String> {
    let mut reader = Reader::open(path.as_ref()).map_err(|error| format!("{path}: {error}"))?;
    let mut checker = Checker::new();
    let started = Instant::now();
    while let Some(block) = reader.next() {
        let block = block.map_err(|error| format!("{path}: {error}"))?;
        checker.block(&block, reader.last_length)?;
    }
    print!("{}", checker.summary.text());
    println!("checked in {:.1} s", started.elapsed().as_secs_f64());
    Ok(())
}

fn main() -> ExitCode {
    let mut words = std::env::args().skip(1);
    let command = words.next();
    let result = match command.as_deref() {
        Some("generate") => arguments(words).and_then(|arguments| generate(&arguments)),
        Some("config") => arguments(words).and_then(|arguments| {
            let config = config(&arguments)?;
            print!(
                "{}",
                toml::to_string(&config).map_err(|error| error.to_string())?
            );
            Ok(())
        }),
        Some("check") => match (words.next(), words.next()) {
            (Some(path), None) => check(&path),
            _ => Err(USAGE.into()),
        },
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}
