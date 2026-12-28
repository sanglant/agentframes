use std::path::{Path, PathBuf};
use std::str::FromStr;

use agentframes::render::{self, RenderOptions};
use anyhow::{Context, Result};

const USAGE: &str = "agentframes render <film.json> -o out.mp4 [--encoder x264|x264-quick|x264-<preset>|vaapi|lossless|null] [--scale N] [--jobs N] [--threads N] [--chunk FRAMES] [--cache DIR]\nagentframes frame <film.json> <seconds> out.png\nagentframes measure <film.json> '[{\"font\":..,\"size\":..,\"ls\":..,\"text\":..}]'";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("render") => render(&args),
        Some("frame") => still(&args),
        Some("measure") => measure(&args),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(e) = done {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn number<T: FromStr>(args: &[String], name: &str) -> Result<Option<T>> {
    let parse = |v: String| v.parse().ok().with_context(|| format!("{name} needs a whole number, not \"{v}\""));
    arg(args, name).map(parse).transpose()
}

fn nth(args: &[String], i: usize) -> Result<&str> {
    args.get(i).map(String::as_str).with_context(|| format!("an argument is missing\n{USAGE}"))
}

fn measure(args: &[String]) -> Result<()> {
    let widths = render::measure(Path::new(nth(args, 1)?), nth(args, 2)?)?;
    println!("{}", serde_json::to_string(&widths)?);
    Ok(())
}

fn still(args: &[String]) -> Result<()> {
    let (film, base) = render::load(Path::new(nth(args, 1)?))?;
    let time = nth(args, 2)?;
    let seconds = time.parse().ok().with_context(|| format!("\"{time}\" is not a time in seconds"))?;
    render::still(&film, &base, seconds, Path::new(nth(args, 3)?))
}

fn render(args: &[String]) -> Result<()> {
    let (film, base) = render::load(Path::new(nth(args, 1)?))?;
    let out = arg(args, "-o").context("-o out.mp4 is missing")?;
    let options = RenderOptions {
        encoder: arg(args, "--encoder").unwrap_or("x264".into()),
        scale: number(args, "--scale")?.unwrap_or(1),
        jobs: number(args, "--jobs")?,
        threads: number(args, "--threads")?,
        chunk: number(args, "--chunk")?,
        cache: arg(args, "--cache").map(PathBuf::from),
    };
    let report = render::render(&film, &base, Path::new(&out), &options)?;
    for s in &report.scenes {
        if s.cached {
            println!("  {:<10} {:>4} frames  cached", s.id, s.frames);
        } else {
            println!(
                "  {:<10} {:>4} frames in {} chunks, longest {:.2}s, repainted {:.1}% of pixels",
                s.id, s.frames, s.chunks, s.longest, s.repainted
            );
        }
    }
    println!("{out}: {} frames in {:.2}s", report.frames, report.seconds);
    Ok(())
}
