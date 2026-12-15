use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

fn main() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|arg| arg == "--dump-single-json") {
        let scenario = env::var("WSV_FIXTURE_CAPTIONS").unwrap_or_else(|_| "none".to_owned());
        let info = match scenario.as_str() {
            "creator" => {
                r#"{"language":"en","subtitles":{"en":[{"ext":"vtt"}]},"automatic_captions":{"en-orig":[{"ext":"vtt"}]}}"#
            }
            "automatic" => r#"{"language":"en","automatic_captions":{"en-orig":[{"ext":"vtt"}]}}"#,
            _ => r#"{}"#,
        };
        println!("{info}");
        return;
    }
    if args.contains(&"--write-subs".to_owned()) || args.contains(&"--write-auto-subs".to_owned()) {
        let auto = args.contains(&"--write-auto-subs".to_owned());
        let scenario = env::var("WSV_FIXTURE_CAPTIONS").unwrap_or_else(|_| "none".to_owned());
        let expected = if auto { "automatic" } else { "creator" };
        let language = args
            .iter()
            .position(|arg| arg == "--sub-langs")
            .map(|index| args[index + 1].as_str())
            .unwrap_or("");
        if scenario == expected && (language == "en" || language == "en-orig") {
            let template = args
                .iter()
                .position(|arg| arg == "-o")
                .map(|index| &args[index + 1])
                .unwrap();
            let path = PathBuf::from(template.replace("%(ext)s", "en.vtt"));
            fs::write(
                path,
                "WEBVTT\n\n00:00:00.100 --> 00:00:00.800\n<c>Hello &amp; Kumusta</c>\n\n00:00:00.800 --> 00:00:01.500\nFollow me.\n",
            )
            .unwrap();
        }
        return;
    }
    if args.iter().any(|arg| arg == "-frames:v") {
        if args.contains(&"rawvideo".to_owned()) {
            let visual = env::var("WSV_FIXTURE_VISUAL").unwrap_or_else(|_| "static".to_owned());
            let time = args
                .iter()
                .position(|arg| arg == "-ss")
                .and_then(|i| args.get(i + 1))
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(0.0);
            let step = (time * 2.0).floor() as u8;
            let value = if visual == "changing" {
                40u8.saturating_add(step.saturating_mul(60))
            } else {
                80
            };
            io::stdout().write_all(&vec![value; 64 * 36]).unwrap();
            return;
        }
        fs::write(args.last().unwrap(), b"\xff\xd8fixture-jpeg").unwrap();
        return;
    }
    if args.contains(&"s16le".to_owned()) {
        let signal = env::var("WSV_FIXTURE_AUDIO_SIGNAL").unwrap_or_else(|_| "active".to_owned());
        let amplitude: i16 = if signal == "silent" { 0 } else { 10_000 };
        let bytes = amplitude.to_le_bytes().repeat(4_000);
        io::stdout().write_all(&bytes).unwrap();
        return;
    }
    if let Some(index) = args.iter().position(|arg| arg == "-o") {
        let path = PathBuf::from(args[index + 1].replace("%(ext)s", "mp4"));
        fs::write(&path, b"fixture video").unwrap();
        println!("{}", path.display());
        return;
    }
    if args.contains(&"format=duration".to_owned()) {
        println!("2.0");
        return;
    }
    if args.contains(&"stream=codec_type".to_owned()) {
        let audio =
            env::var("WSV_FIXTURE_AUDIO").unwrap_or_else(|_| "present".to_owned()) == "present";
        let video =
            env::var("WSV_FIXTURE_VIDEO").unwrap_or_else(|_| "present".to_owned()) == "present";
        let mut streams = Vec::new();
        if video {
            streams.push(r#"{"codec_type":"video"}"#);
        }
        if audio {
            streams.push(r#"{"codec_type":"audio"}"#);
        }
        println!(r#"{{"streams":[{}]}}"#, streams.join(","));
        return;
    }
    if args.contains(&"-select_streams".to_owned()) {
        if env::var("WSV_FIXTURE_AUDIO").unwrap_or_else(|_| "present".to_owned()) == "present" {
            println!("1");
        }
        return;
    }
    if args.contains(&"--output_dir".to_owned()) {
        if let Some(marker) = env::var_os("WSV_FIXTURE_WHISPER_MARKER") {
            fs::write(marker, b"called").unwrap();
        }
        let directory =
            PathBuf::from(&args[args.iter().position(|arg| arg == "--output_dir").unwrap() + 1]);
        fs::write(directory.join("audio.json"), r#"{"language":"tl","segments":[{"start":1.25,"end":2.75,"text":"Kumusta, this is Taglish."}]}"#).unwrap();
        return;
    }
    if args.contains(&"-vn".to_owned()) {
        fs::write(args.last().unwrap(), b"fixture audio").unwrap();
    }
}
