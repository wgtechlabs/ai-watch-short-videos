use std::env;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use wait_timeout::ChildExt;

#[derive(Debug, PartialEq)]
struct Cue {
    start: f64,
    end: f64,
    text: String,
}

#[derive(Debug)]
struct Transcript {
    source: String,
    language: Option<String>,
    cues: Vec<Cue>,
}

#[cfg(test)]
fn json_string(value: &str) -> String {
    let mut output = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            c if c <= '\u{001f}' => output.push_str(&format!("\\u{:04x}", c as u32)),
            c => output.push(c),
        }
    }
    output.push('"');
    output
}

fn parse_time(value: &str) -> Option<f64> {
    let mut seconds = 0.0;
    let mut count = 0;
    for part in value.trim().split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
        count += 1;
    }
    if (2..=3).contains(&count) && seconds.is_finite() && seconds >= 0.0 {
        Some((seconds * 1000.0).round() / 1000.0)
    } else {
        None
    }
}

fn decode_entities(value: &str) -> String {
    let mut result = String::new();
    let mut rest = value;
    while let Some(index) = rest.find('&') {
        result.push_str(&rest[..index]);
        rest = &rest[index + 1..];
        if let Some(end) = rest.find(';') {
            let entity = &rest[..end];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(character) = decoded {
                result.push(character);
                rest = &rest[end + 1..];
            } else {
                result.push('&');
            }
        } else {
            result.push('&');
        }
    }
    result.push_str(rest);
    result
}

fn strip_tags(value: &str) -> String {
    let mut output = String::new();
    let mut in_tag = false;
    for character in value.chars() {
        match character {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => output.push(c),
            _ => (),
        }
    }
    decode_entities(&output)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_vtt(data: &str) -> Vec<Cue> {
    let normalized = data
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut cues = Vec::new();
    for block in normalized.split("\n\n") {
        let lines = block.lines().collect::<Vec<_>>();
        if lines.is_empty()
            || lines[0].starts_with("WEBVTT")
            || lines[0].starts_with("NOTE")
            || lines[0].starts_with("STYLE")
            || lines[0].starts_with("REGION")
        {
            continue;
        }
        for index in 0..lines.len().min(2) {
            let Some((start, remainder)) = lines[index].split_once("-->") else {
                continue;
            };
            let end = remainder.split_whitespace().next().unwrap_or("");
            let (Some(start), Some(end)) = (parse_time(start), parse_time(end)) else {
                continue;
            };
            let text = strip_tags(&lines[index + 1..].join(" "));
            if end > start && !text.is_empty() {
                cues.push(Cue { start, end, text });
            }
            break;
        }
    }
    cues
}

fn platform(url: &str) -> Result<&'static str, String> {
    let lower = url.to_ascii_lowercase();
    let host = lower
        .split("/")
        .nth(2)
        .ok_or("Expected an http(s) video URL")?;
    if !lower.starts_with("https://") && !lower.starts_with("http://") {
        return Err("Expected an http(s) video URL".to_owned());
    }
    let host = host
        .split('@')
        .last()
        .unwrap_or(host)
        .split(':')
        .next()
        .unwrap_or(host);
    for (domain, name) in [
        ("youtube.com", "youtube"),
        ("youtu.be", "youtube"),
        ("facebook.com", "facebook"),
        ("fb.watch", "facebook"),
        ("instagram.com", "instagram"),
        ("tiktok.com", "tiktok"),
    ] {
        if host == domain || host.ends_with(&format!(".{domain}")) {
            return Ok(name);
        }
    }
    Err("Unsupported video host".to_owned())
}

fn executable(program: &str) -> Option<PathBuf> {
    let variable = format!(
        "WATCH_SHORT_VIDEOS_{}",
        program.to_ascii_uppercase().replace('-', "_")
    );
    if let Some(path) = env::var_os(&variable) {
        return Some(PathBuf::from(path));
    }
    let path = env::var_os("PATH")?;
    #[cfg(windows)]
    let extensions = [".exe", ".cmd", ".bat", ""];
    #[cfg(not(windows))]
    let extensions = [""];
    for directory in env::split_paths(&path) {
        for extension in extensions {
            let candidate = directory.join(format!("{program}{extension}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn output_timeout(
    program: &str,
    args: &[String],
    timeout: Duration,
    timeout_hint: &str,
) -> Result<Output, String> {
    let executable = executable(program).unwrap_or_else(|| PathBuf::from(program));
    let mut child = Command::new(executable)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            format!("Could not start {program}. Install it and make it available on PATH. {error}")
        })?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or("Could not capture process stdout")?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or("Could not capture process stderr")?;
    let stdout_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let stderr_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    let status = match child.wait_timeout(timeout) {
        Ok(Some(status)) => status,
        Ok(None) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_reader.join();
            let _ = stderr_reader.join();
            return Err(format!("{program} timed out {timeout_hint}"));
        }
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_reader.join();
            let _ = stderr_reader.join();
            return Err(error.to_string());
        }
    };
    let result = Output {
        status,
        stdout: stdout_reader.join().unwrap_or_default(),
        stderr: stderr_reader.join().unwrap_or_default(),
    };
    if result.status.success() {
        return Ok(result);
    }
    let detail = String::from_utf8_lossy(&result.stderr)
        .lines()
        .last()
        .unwrap_or("")
        .trim()
        .to_owned();
    Err(if detail.is_empty() {
        format!("{program} failed {timeout_hint}")
    } else {
        detail
    })
}

fn output(program: &str, args: &[String], hint: &str) -> Result<Output, String> {
    output_timeout(program, args, Duration::from_secs(30), hint)
}

fn run_text(program: &str, args: &[String], hint: &str) -> Result<String, String> {
    let result = output(program, args, hint)?;
    Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

fn run_text_timeout(
    program: &str,
    args: &[String],
    timeout: Duration,
    hint: &str,
) -> Result<String, String> {
    let result = output_timeout(program, args, timeout, hint)?;
    Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

fn arg(value: &str) -> String {
    value.to_owned()
}

fn caption_from_directory(directory: &Path, source: &str) -> Option<Transcript> {
    let mut paths = fs::read_dir(directory)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "vtt"))
        .collect::<Vec<_>>();
    paths.sort();
    for path in paths {
        let language = path
            .file_stem()?
            .to_string_lossy()
            .split('.')
            .last()?
            .to_owned();
        let data = fs::read_to_string(&path).ok()?;
        let cues = parse_vtt(&data);
        if !cues.is_empty() {
            return Some(Transcript {
                source: source.to_owned(),
                language: Some(language),
                cues,
            });
        }
    }
    None
}

fn caption_info(url: &str) -> Result<Value, String> {
    caption_info_timeout(url, Duration::from_secs(60))
}

fn caption_info_timeout(url: &str, timeout: Duration) -> Result<Value, String> {
    let result = run_text_timeout(
        "yt-dlp",
        &[
            arg("--ignore-config"),
            arg("--no-playlist"),
            arg("--no-cache-dir"),
            arg("--dump-single-json"),
            arg("--"),
            arg(url),
        ],
        timeout,
        "while reading caption metadata",
    )?;
    serde_json::from_str(&result)
        .map_err(|error| format!("Could not read caption metadata. {error}"))
}

fn vtt_languages(info: &Value, field: &str) -> Vec<String> {
    let tracks = info.get(field).and_then(Value::as_object);
    let mut languages = tracks
        .map(|tracks| {
            tracks
                .iter()
                .filter_map(|(language, formats)| {
                    let valid = !language.is_empty()
                        && language
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
                    let has_vtt = formats.as_array().is_some_and(|formats| {
                        formats
                            .iter()
                            .any(|fmt| fmt.get("ext").and_then(Value::as_str) == Some("vtt"))
                    });
                    (valid && has_vtt).then_some(language.clone())
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    languages.sort();
    languages
}

fn caption_summary(info: Option<&Value>) -> Value {
    let Some(info) = info else {
        return json!({"inspection": "unknown", "creator_vtt": null, "automatic_vtt": null});
    };
    let summarize = |field: &str| {
        let mut languages = vtt_languages(info, field);
        let count = languages.len();
        languages.truncate(8);
        json!({
            "vtt_tracks_available": count > 0,
            "language_count": count,
            "languages": languages,
            "languages_truncated": count > 8
        })
    };
    json!({
        "inspection": "complete",
        "creator_vtt": summarize("subtitles"),
        "automatic_vtt": summarize("automatic_captions")
    })
}

fn captions(url: &str, scratch: &Path) -> Result<Option<Transcript>, String> {
    let info = caption_info(url)?;
    let media_language = info.get("language").and_then(Value::as_str).unwrap_or("");
    for (field, flag, source) in [
        ("subtitles", "--write-subs", "creator"),
        ("automatic_captions", "--write-auto-subs", "automatic"),
    ] {
        let mut languages = vtt_languages(&info, field);
        languages.sort_by_key(|language| {
            (
                language != media_language,
                !language.ends_with("-orig"),
                language.split('-').next().unwrap_or("") != "en",
                language.clone(),
            )
        });
        let deadline = Instant::now() + Duration::from_secs(60);
        for language in languages.into_iter().take(3) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let directory = scratch.join(format!("{source}-{language}"));
            fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
            let template = directory
                .join("captions.%(ext)s")
                .to_string_lossy()
                .into_owned();
            let args = vec![
                arg("--ignore-config"),
                arg("--no-playlist"),
                arg("--no-cache-dir"),
                arg("--skip-download"),
                arg(flag),
                arg("--sub-langs"),
                arg(&language),
                arg("--sub-format"),
                arg("vtt"),
                arg("-o"),
                template,
                arg("--"),
                arg(url),
            ];
            if output_timeout("yt-dlp", &args, remaining, "while retrieving captions").is_ok() {
                if let Some(transcript) = caption_from_directory(&directory, source) {
                    return Ok(Some(transcript));
                }
            }
        }
    }
    Ok(None)
}

fn scan_caption_cues(url: &str, scratch: &Path) -> (Value, Option<Transcript>, bool) {
    let info = match caption_info_timeout(url, Duration::from_secs(15)) {
        Ok(info) => info,
        Err(_) => return (caption_summary(None), None, true),
    };
    let summary = caption_summary(Some(&info));
    let media_language = info.get("language").and_then(Value::as_str).unwrap_or("");
    let deadline = Instant::now() + Duration::from_secs(20);
    for (field, flag, source) in [
        ("subtitles", "--write-subs", "creator"),
        ("automatic_captions", "--write-auto-subs", "automatic"),
    ] {
        let mut languages = vtt_languages(&info, field);
        languages.sort_by_key(|language| {
            (
                language != media_language,
                !language.ends_with("-orig"),
                language.split('-').next().unwrap_or("") != "en",
                language.clone(),
            )
        });
        for language in languages.into_iter().take(2) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let directory = scratch.join(format!("scan-{source}-{language}"));
            if fs::create_dir_all(&directory).is_err() {
                continue;
            }
            let template = directory
                .join("captions.%(ext)s")
                .to_string_lossy()
                .into_owned();
            let args = vec![
                arg("--ignore-config"),
                arg("--no-playlist"),
                arg("--no-cache-dir"),
                arg("--skip-download"),
                arg(flag),
                arg("--sub-langs"),
                arg(&language),
                arg("--sub-format"),
                arg("vtt"),
                arg("-o"),
                template,
                arg("--"),
                arg(url),
            ];
            if output_timeout(
                "yt-dlp",
                &args,
                remaining.min(Duration::from_secs(8)),
                "while sampling caption timestamps",
            )
            .is_ok()
            {
                if let Some(transcript) = caption_from_directory(&directory, source) {
                    return (summary, Some(transcript), false);
                }
            }
        }
    }
    (summary, None, false)
}

fn local_transcription(video: &Path, scratch: &Path) -> Result<Transcript, String> {
    let audio = run_text(
        "ffprobe",
        &[
            arg("-v"),
            arg("error"),
            arg("-select_streams"),
            arg("a:0"),
            arg("-show_entries"),
            arg("stream=index"),
            arg("-of"),
            arg("csv=p=0"),
            video.to_string_lossy().into_owned(),
        ],
        "while checking audio",
    )?;
    if audio.is_empty() {
        return Err("The video has no audio stream to transcribe.".to_owned());
    }
    let wav = scratch.join("audio.wav");
    output_timeout(
        "ffmpeg",
        &[
            arg("-hide_banner"),
            arg("-loglevel"),
            arg("error"),
            arg("-i"),
            video.to_string_lossy().into_owned(),
            arg("-vn"),
            arg("-ac"),
            arg("1"),
            arg("-ar"),
            arg("16000"),
            arg("-c:a"),
            arg("pcm_s16le"),
            wav.to_string_lossy().into_owned(),
        ],
        Duration::from_secs(180),
        "while extracting audio",
    )?;
    output_timeout(
        "whisper",
        &[
            wav.to_string_lossy().into_owned(),
            arg("--model"),
            arg("base"),
            arg("--output_format"),
            arg("json"),
            arg("--output_dir"),
            scratch.to_string_lossy().into_owned(),
            arg("--fp16"),
            arg("False"),
            arg("--verbose"),
            arg("False"),
        ],
        Duration::from_secs(1800),
        "while running local Whisper",
    )?;
    let data = fs::read_to_string(scratch.join("audio.json"))
        .map_err(|error| format!("Whisper did not produce timestamped JSON output. {error}"))?;
    let data: Value = serde_json::from_str(&data)
        .map_err(|error| format!("Whisper returned invalid JSON. {error}"))?;
    let language = data
        .get("language")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let cues = data
        .get("segments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|segment| {
            let start = segment.get("start")?.as_f64()?;
            let end = segment.get("end")?.as_f64()?;
            let text = segment
                .get("text")?
                .as_str()?
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            (start.is_finite() && end.is_finite() && end > start && !text.is_empty()).then_some(
                Cue {
                    start: (start * 1000.0).round() / 1000.0,
                    end: (end * 1000.0).round() / 1000.0,
                    text,
                },
            )
        })
        .collect::<Vec<_>>();
    if cues.is_empty() {
        return Err("Local Whisper returned no timestamped speech.".to_owned());
    }
    Ok(Transcript {
        source: "local-whisper".to_owned(),
        language,
        cues,
    })
}

fn stream_presence(video: &Path) -> (Option<bool>, Option<bool>) {
    let Ok(text) = run_text_timeout(
        "ffprobe",
        &[
            arg("-v"),
            arg("error"),
            arg("-show_entries"),
            arg("stream=codec_type"),
            arg("-of"),
            arg("json"),
            video.to_string_lossy().into_owned(),
        ],
        Duration::from_secs(30),
        "while inspecting media streams",
    ) else {
        return (None, None);
    };
    let Ok(info) = serde_json::from_str::<Value>(&text) else {
        return (None, None);
    };
    let Some(streams) = info.get("streams").and_then(Value::as_array) else {
        return (None, None);
    };
    let has_audio = streams
        .iter()
        .any(|stream| stream.get("codec_type").and_then(Value::as_str) == Some("audio"));
    let has_video = streams
        .iter()
        .any(|stream| stream.get("codec_type").and_then(Value::as_str) == Some("video"));
    (Some(has_audio), Some(has_video))
}

fn presence_name(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "present",
        Some(false) => "absent",
        None => "unknown",
    }
}

fn low_resolution_visual_scan(video: &Path, duration: f64) -> Result<Value, String> {
    const WIDTH: usize = 64;
    const HEIGHT: usize = 36;
    const PIXEL_COUNT: usize = WIDTH * HEIGHT;
    const SAMPLE_COUNT: usize = 4;
    let mut samples: Vec<(f64, Vec<u8>)> = Vec::new();
    for index in 0..SAMPLE_COUNT {
        let timestamp = (index as f64 + 0.5) * duration / SAMPLE_COUNT as f64;
        let args = vec![
            arg("-hide_banner"), arg("-loglevel"), arg("error"), arg("-ss"),
            format!("{timestamp:.3}"), arg("-i"), video.to_string_lossy().into_owned(),
            arg("-frames:v"), arg("1"), arg("-vf"),
            arg("scale=64:36:force_original_aspect_ratio=decrease,pad=64:36:(ow-iw)/2:(oh-ih)/2,format=gray"),
            arg("-f"), arg("rawvideo"), arg("pipe:1"),
        ];
        let output = output_timeout(
            "ffmpeg",
            &args,
            Duration::from_secs(15),
            "while sampling low-resolution visual changes",
        )?;
        if output.stdout.len() != PIXEL_COUNT {
            return Err(format!(
                "Expected {PIXEL_COUNT} scan pixels but received {}",
                output.stdout.len()
            ));
        }
        samples.push((timestamp, output.stdout));
    }
    let sample_times = samples
        .iter()
        .map(|(time, _)| (time * 100.0).round() / 100.0)
        .collect::<Vec<_>>();
    let mut differences = Vec::new();
    let mut strong_change_times = Vec::new();
    for pair in samples.windows(2) {
        let score = pair[0]
            .1
            .iter()
            .zip(&pair[1].1)
            .map(|(left, right)| (*left as i32 - *right as i32).unsigned_abs() as f64)
            .sum::<f64>()
            / (PIXEL_COUNT as f64 * 255.0);
        let score = (score * 1000.0).round() / 1000.0;
        differences.push(score);
        if score >= 0.10 {
            strong_change_times.push((pair[1].0 * 100.0).round() / 100.0);
        }
    }
    let visual_change = if differences.iter().any(|score| *score >= 0.10) {
        "changing"
    } else {
        "low_change"
    };
    let has_strong_change = differences.iter().any(|score| *score >= 0.10);
    let mut ranked_diffs = differences
        .iter()
        .enumerate()
        .filter(|(_, score)| {
            if has_strong_change {
                **score >= 0.10
            } else {
                **score >= 0.02
            }
        })
        .map(|(index, score)| (samples[index + 1].0, *score))
        .collect::<Vec<_>>();
    ranked_diffs.sort_by(|left, right| right.1.total_cmp(&left.1));
    ranked_diffs.truncate(if has_strong_change { 3 } else { 2 });
    let mut visual_candidates = ranked_diffs.iter().enumerate().map(|(index, (time, score))| {
        let strong = *score >= 0.10;
        json!({
            "rank": index + 1,
            "timestamp_seconds": (time * 100.0).round() / 100.0,
            "score": score,
            "reason_code": if strong { "sampled_visual_change" } else { "weak_sampled_difference" },
            "reason": if strong {
                format!("Adjacent low-resolution samples differ by {score:.3}, meeting the 0.10 threshold.")
            } else {
                format!("Largest observed adjacent-sample difference ({score:.3}) is below the 0.10 change threshold.")
            }
        })
    }).collect::<Vec<_>>();
    let representative_timestamp = samples
        .iter()
        .map(|(time, _)| *time)
        .filter(|time| {
            !ranked_diffs
                .iter()
                .any(|(candidate, _)| (candidate - time).abs() < 1.0)
        })
        .min_by(|left, right| {
            (left - duration / 2.0)
                .abs()
                .total_cmp(&(right - duration / 2.0).abs())
        });
    if !has_strong_change {
        if let Some(time) = representative_timestamp {
            visual_candidates.push(json!({
                "rank": visual_candidates.len() + 1,
                "timestamp_seconds": (time * 100.0).round() / 100.0,
                "reason_code": "representative_low_motion",
                "reason": "Representative sample from a low-change clip; this is not a judgment that visuals are irrelevant."
            }));
        }
    }
    Ok(json!({
        "status": "sampled",
        "method": "4 grayscale 64x36 samples; adjacent mean absolute pixel difference normalized to 0..1",
        "change_candidate_threshold": 0.10,
        "sample_timestamps_seconds": sample_times,
        "adjacent_difference_scores": differences,
        "change_candidate_timestamps_seconds": strong_change_times,
        "visual_candidates": visual_candidates,
        "candidate_limit": 3,
        "sampling_caveat": "Sparse samples may miss brief changes, screen text, or semantic events.",
        "change_signal": visual_change,
        "on_screen_text": "not_assessed",
        "visual_semantics": "not_assessed"
    }))
}

fn caption_audio_candidates(transcript: &Transcript) -> Value {
    let mut cues = transcript
        .cues
        .iter()
        .map(|cue| (cue.start, cue.end))
        .collect::<Vec<_>>();
    cues.sort_by(|left, right| left.0.total_cmp(&right.0));
    let mut intervals: Vec<(f64, f64)> = Vec::new();
    for (start, end) in cues {
        if let Some(last) = intervals.last_mut() {
            if start <= last.1 + 0.8 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        intervals.push((start, end));
    }
    intervals.sort_by(|left, right| (right.1 - right.0).total_cmp(&(left.1 - left.0)));
    let candidates = intervals
        .into_iter()
        .take(3)
        .enumerate()
        .map(|(index, (start, end))| {
            json!({
                "rank": index + 1,
                "start_seconds": start,
                "end_seconds": end,
                "timestamp_seconds": start,
                "reason_code": "usable_caption_interval",
                "reason": "Timestamp range from a usable WebVTT cue cluster; caption text omitted."
            })
        })
        .collect::<Vec<_>>();
    json!({
        "status": "caption_timestamps_available",
        "basis": transcript.source,
        "speech_content_verified": false,
        "importance_assessed": false,
        "candidates": candidates,
        "candidate_limit": 3
    })
}

fn volume_audio_candidates(video: &Path, duration: f64) -> Result<Value, String> {
    const RATE: usize = 2_000;
    const WINDOW_SECONDS: usize = 2;
    const WINDOW_SAMPLES: usize = RATE * WINDOW_SECONDS;
    const THRESHOLD: f64 = 0.01;
    let output = output_timeout(
        "ffmpeg",
        &[
            arg("-hide_banner"),
            arg("-loglevel"),
            arg("error"),
            arg("-i"),
            video.to_string_lossy().into_owned(),
            arg("-t"),
            format!("{duration:.3}"),
            arg("-vn"),
            arg("-ac"),
            arg("1"),
            arg("-ar"),
            RATE.to_string(),
            arg("-f"),
            arg("s16le"),
            arg("pipe:1"),
        ],
        Duration::from_secs(30),
        "while sampling local audio volume",
    )?;
    let samples = output
        .stdout
        .chunks_exact(2)
        .map(|bytes| i16::from_le_bytes([bytes[0], bytes[1]]) as f64 / 32768.0)
        .collect::<Vec<_>>();
    if samples.is_empty() {
        return Ok(
            json!({"status":"unknown_no_audio_samples","basis":"local_volume_scan","speech_content_verified":false,"importance_assessed":false,"candidates":[]}),
        );
    }
    let mut peaks = samples
        .chunks(WINDOW_SAMPLES)
        .enumerate()
        .filter_map(|(index, window)| {
            if window.is_empty() {
                return None;
            }
            let rms = (window.iter().map(|sample| sample * sample).sum::<f64>()
                / window.len() as f64)
                .sqrt();
            (rms >= THRESHOLD).then_some((
                index as f64 * WINDOW_SECONDS as f64,
                (index + 1) as f64 * WINDOW_SECONDS as f64,
                rms,
            ))
        })
        .collect::<Vec<_>>();
    peaks.sort_by(|left, right| right.2.total_cmp(&left.2));
    let mut selected: Vec<(f64, f64, f64)> = Vec::new();
    for peak in peaks {
        let center = (peak.0 + peak.1) / 2.0;
        if selected
            .iter()
            .all(|old| ((old.0 + old.1) / 2.0 - center).abs() >= 8.0)
        {
            selected.push(peak);
            if selected.len() == 3 {
                break;
            }
        }
    }
    let candidates = selected.iter().enumerate().map(|(index, (start, end, rms))| {
        let end = end.min(duration);
        json!({
            "rank": index + 1,
            "start_seconds": (start * 100.0).round() / 100.0,
            "end_seconds": (end * 100.0).round() / 100.0,
            "timestamp_seconds": ((start + end) * 50.0).round() / 100.0,
            "rms": (rms * 1000.0).round() / 1000.0,
            "reason_code": "audible_activity_by_rms",
            "reason": format!("Local 2-second RMS {:.3} exceeds {:.2}; could be speech, music, or noise, not verified speech or importance.", rms, THRESHOLD)
        })
    }).collect::<Vec<_>>();
    Ok(json!({
        "status": if candidates.is_empty() { "no_audible_activity_detected_at_scan_resolution" } else { "sampled_audible_activity" },
        "basis": "local_volume_scan",
        "method": "mono 2kHz PCM, 2-second RMS windows; top 3 peaks at least 8 seconds apart",
        "rms_threshold": THRESHOLD,
        "speech_content_verified": false,
        "importance_assessed": false,
        "candidates": candidates,
        "candidate_limit": 3
    }))
}

fn scan_report(
    url: &str,
    platform_name: &str,
    mode: &str,
    video: &Path,
    duration: f64,
    scratch: &Path,
) -> Value {
    let (audio, video_stream) = stream_presence(video);
    let (caption_data, caption_transcript, caption_unknown) = scan_caption_cues(url, scratch);
    let (visual_scan, visual_unavailable) = if video_stream == Some(false) {
        (
            json!({"status":"unavailable_no_video_stream","on_screen_text":"not_assessed","visual_semantics":"not_assessed"}),
            false,
        )
    } else {
        match low_resolution_visual_scan(video, duration) {
            Ok(report) => (report, false),
            Err(_) => (
                json!({"status":"unknown","on_screen_text":"not_assessed","visual_semantics":"not_assessed"}),
                true,
            ),
        }
    };
    let mut limitations = vec![
        "Speech content is unknown: scan mode does not transcribe audio or inspect caption text."
            .to_owned(),
        "Visual change is a low-resolution pixel signal, not a measure of semantic relevance."
            .to_owned(),
        "On-screen text is not assessed; request visual or combined analysis when it may matter."
            .to_owned(),
    ];
    if caption_unknown {
        limitations.push(
            "Caption-track availability is unknown because yt-dlp metadata was unavailable."
                .to_owned(),
        );
    }
    if visual_unavailable {
        limitations.push("Low-resolution visual change sampling was unavailable.".to_owned());
    }
    let audio_candidates = match (audio, caption_transcript.as_ref()) {
        (Some(false), _) => {
            json!({"status":"no_audio_stream","basis":"stream_probe","speech_content_verified":false,"importance_assessed":false,"candidates":[]})
        }
        (Some(true), Some(transcript)) => caption_audio_candidates(transcript),
        (Some(true), None) => match volume_audio_candidates(video, duration) {
            Ok(report) => report,
            Err(_) => {
                json!({"status":"unknown_volume_sampling_unavailable","basis":"local_volume_scan","speech_content_verified":false,"importance_assessed":false,"candidates":[]})
            }
        },
        (None, _) => {
            json!({"status":"unknown_audio_stream","basis":"stream_probe","speech_content_verified":false,"importance_assessed":false,"candidates":[]})
        }
    };
    json!({
        "source_url": url,
        "platform": platform_name,
        "mode": mode,
        "analysis": "scan",
        "duration_seconds": duration,
        "video_path": video,
        "frames": [],
        "audio_transcript": null,
        "captions": null,
        "audio_stream": presence_name(audio),
        "video_stream": presence_name(video_stream),
        "speech_content": "unknown_not_transcribed",
        "caption_tracks": caption_data,
        "visual_scan": visual_scan,
        "audio_candidates": audio_candidates,
        "limitations": limitations
    })
}

fn execute(
    url: &str,
    mode: &str,
    analysis: &str,
    output_dir: &Path,
    timestamps: Option<&[f64]>,
) -> Result<PathBuf, String> {
    let platform = platform(url)?;
    if !["scan", "combined", "transcript", "visual"].contains(&analysis) {
        return Err("--analysis must be scan, combined, transcript, or visual".to_owned());
    }
    if !["fast", "full"].contains(&mode) {
        return Err("--mode must be fast or full".to_owned());
    }
    if timestamps.is_some() && !["visual", "combined"].contains(&analysis) {
        return Err("--timestamps can be used only with visual or combined analysis".to_owned());
    }
    for program in ["yt-dlp", "ffmpeg", "ffprobe"] {
        if executable(program).is_none() {
            return Err(format!("Install {program} and make it available on PATH"));
        }
    }
    fs::create_dir_all(output_dir)
        .map_err(|error| format!("Could not create output directory. {error}"))?;
    let hash = Sha256::digest(url.as_bytes());
    let cache_key = hash
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let folder = output_dir
        .canonicalize()
        .unwrap_or_else(|_| output_dir.to_path_buf())
        .join(cache_key);
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let result = (|| {
        let valid_extensions = [
            "mp4", "webm", "mkv", "mov", "flv", "3gp", "ts", "avi", "m4v",
        ];
        let video = fs::read_dir(&folder)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_stem().is_some_and(|stem| stem == "video")
                    && path.extension().is_some_and(|ext| {
                        valid_extensions.contains(&ext.to_string_lossy().as_ref())
                    })
                    && path.is_file()
                    && path.metadata().is_ok_and(|m| m.len() > 0)
            })
            .min()
            .map(Ok)
            .unwrap_or_else(|| download_video(url, &folder))?;
        let duration = run_text(
            "ffprobe",
            &[
                arg("-v"),
                arg("error"),
                arg("-show_entries"),
                arg("format=duration"),
                arg("-of"),
                arg("default=noprint_wrappers=1:nokey=1"),
                video.to_string_lossy().into_owned(),
            ],
            "while reading video duration",
        )?
        .parse::<f64>()
        .map_err(|_| "Unable to determine video duration".to_owned())?;
        if !duration.is_finite() || duration <= 0.0 {
            return Err("Unable to determine video duration".to_owned());
        }
        if duration > 600.0 {
            return Err("Video exceeds the 10-minute short-video limit".to_owned());
        }

        if let Some(timestamps) = timestamps {
            if timestamps.iter().any(|timestamp| *timestamp >= duration) {
                return Err(
                    "Selected timestamps must be earlier than the video duration".to_owned(),
                );
            }
        }

        if analysis == "scan" {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let scratch = folder.join(format!("scan-tmp-{}-{nonce}", std::process::id()));
            fs::create_dir_all(&scratch).map_err(|error| error.to_string())?;
            let report = scan_report(url, platform, mode, &video, duration, &scratch);
            let _ = fs::remove_dir_all(&scratch);
            let path = folder.join(format!("context-scan-{mode}.json"));
            let staged = folder.join(format!("context-scan-{mode}.json.part"));
            fs::write(
                &staged,
                serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
            )
            .map_err(|error| format!("Could not write scan report. {error}"))?;
            fs::rename(&staged, &path)
                .map_err(|error| format!("Could not commit scan report. {error}"))?;
            return Ok(path);
        }

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let scratch = folder.join(format!("rust-tmp-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&scratch).map_err(|error| error.to_string())?;
        let result = (|| {
            let mut frames = Vec::new();
            let mut limitations = Vec::new();
            if analysis != "transcript" {
                let count = if mode == "fast" { 8 } else { 24 };
                let sample_times = timestamps.map(|times| times.to_vec()).unwrap_or_else(|| {
                    (0..count)
                        .map(|index| (index as f64 + 0.5) * duration / count as f64)
                        .collect()
                });
                let frame_dir = folder.join(mode);
                fs::create_dir_all(&frame_dir).map_err(|error| error.to_string())?;
                for (index, timestamp) in sample_times.into_iter().enumerate() {
                    let filename = if timestamps.is_some() {
                        format!("frame_at_{:010}.jpg", (timestamp * 1000.0).round() as u64)
                    } else {
                        format!("frame_{index:03}.jpg")
                    };
                    let target = frame_dir.join(filename);
                    if !target.is_file() || target.metadata().map(|m| m.len() == 0).unwrap_or(true)
                    {
                        let staged = scratch.join(format!("frame_{index:03}.jpg"));
                        let args = vec![
                            arg("-hide_banner"),
                            arg("-loglevel"),
                            arg("error"),
                            arg("-ss"),
                            timestamp.to_string(),
                            arg("-i"),
                            video.to_string_lossy().into_owned(),
                            arg("-frames:v"),
                            arg("1"),
                            arg("-vf"),
                            arg("scale=640:-2"),
                            staged.to_string_lossy().into_owned(),
                        ];
                        output_timeout(
                            "ffmpeg",
                            &args,
                            Duration::from_secs(30),
                            "while extracting a frame",
                        )
                        .map_err(|issue| {
                            format!("Could not process video frame at {timestamp:.2}s. {issue}")
                        })?;
                        if staged.is_file() && staged.metadata().is_ok_and(|m| m.len() > 0) {
                            fs::rename(&staged, &target).map_err(|error| error.to_string())?;
                        }
                    }
                    if target.is_file() && target.metadata().is_ok_and(|m| m.len() > 0) {
                        frames.push(json!({"timestamp_seconds": ((timestamp * 100.0).round() / 100.0), "path": target}));
                    }
                }
                if frames.is_empty() {
                    return Err("Could not extract any images from the video".to_owned());
                }
                limitations.push("Uniform sampling may miss rapid changes".to_owned());
            }

            let mut caption_result = None;
            let mut audio_transcript = None;
            if analysis != "visual" {
                match captions(url, &scratch) {
                    Ok(result) => caption_result = result,
                    Err(_) => limitations.push("Caption retrieval failed".to_owned()),
                }
                if caption_result.is_none() {
                    if !limitations
                        .iter()
                        .any(|item| item == "Caption retrieval failed")
                    {
                        limitations.push("No supported WebVTT captions were available".to_owned());
                    }
                    if executable("whisper").is_none() {
                        limitations.push("Local speech-to-text is unavailable. Install the local Whisper CLI to transcribe audio.".to_owned());
                    } else {
                        match local_transcription(&video, &scratch) {
                            Ok(transcript) => audio_transcript = Some(transcript),
                            Err(issue) => limitations.push(issue),
                        }
                    }
                }
            }
            let transcript_json = |transcript: Option<&Transcript>| -> Value {
                let Some(transcript) = transcript else {
                    return Value::Null;
                };
                json!({
                    "source": transcript.source,
                    "language": transcript.language,
                    "cues": transcript.cues.iter().map(|cue| json!({
                        "start_seconds": cue.start, "end_seconds": cue.end, "text": cue.text
                    })).collect::<Vec<_>>()
                })
            };
            let manifest = json!({
                "source_url": url, "platform": platform, "mode": mode, "analysis": analysis,
                "duration_seconds": duration, "video_path": video,
                "frames": frames, "audio_transcript": transcript_json(audio_transcript.as_ref()),
                "limitations": limitations, "captions": transcript_json(caption_result.as_ref())
            });
            let name = if analysis == "combined" {
                format!("context-{mode}.json")
            } else {
                format!("context-{analysis}-{mode}.json")
            };
            let path = folder.join(name);
            let staged = scratch.join(path.file_name().unwrap_or_default());
            fs::write(
                &staged,
                serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
            )
            .map_err(|error| format!("Could not write manifest. {error}"))?;
            fs::rename(&staged, &path)
                .map_err(|error| format!("Could not commit manifest. {error}"))?;
            Ok(path)
        })();
        let _ = fs::remove_dir_all(&scratch);
        result
    })();
    result
}

fn download_video(url: &str, folder: &Path) -> Result<PathBuf, String> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let scratch = folder.join(format!("download-{}-{nonce}", std::process::id()));
    fs::create_dir_all(&scratch).map_err(|error| error.to_string())?;
    let template = scratch.join("video.%(ext)s").to_string_lossy().into_owned();
    let result = (|| {
        let downloaded = run_text_timeout(
            "yt-dlp",
            &[
                arg("--ignore-config"),
                arg("--no-playlist"),
                arg("--no-cache-dir"),
                arg("--max-filesize"),
                arg("250M"),
                arg("--print"),
                arg("after_move:filepath"),
                arg("-o"),
                template,
                arg("--"),
                arg(url),
            ],
            Duration::from_secs(180),
            "while downloading the video",
        )
        .map_err(|issue| {
            format!("Could not download video. Check that the link is accessible. {issue}")
        })?;
        let video = PathBuf::from(downloaded);
        if video.parent() != Some(scratch.as_path())
            || video.file_stem().is_none_or(|stem| stem != "video")
            || !video.is_file()
            || video.metadata().map(|m| m.len() == 0).unwrap_or(true)
        {
            return Err(
                "Download did not produce a video file. Check the link and size limit.".to_owned(),
            );
        }
        let destination = folder.join(video.file_name().unwrap_or_default());
        fs::rename(&video, &destination)
            .map_err(|error| format!("Could not keep downloaded video. {error}"))?;
        Ok(destination)
    })();
    let _ = fs::remove_dir_all(&scratch);
    result
}

fn parse_timestamp_list(value: &str) -> Result<Vec<f64>, String> {
    let mut timestamps = value
        .split(',')
        .map(|part| {
            let timestamp = part
                .trim()
                .parse::<f64>()
                .map_err(|_| "--timestamps must be comma-separated seconds".to_owned())?;
            if !timestamp.is_finite() || timestamp < 0.0 {
                return Err("--timestamps must be finite non-negative seconds".to_owned());
            }
            Ok(timestamp)
        })
        .collect::<Result<Vec<_>, String>>()?;
    timestamps.sort_by(f64::total_cmp);
    timestamps.dedup_by(|left, right| (*left - *right).abs() < 0.01);
    if timestamps.is_empty() || timestamps.len() > 8 {
        return Err("--timestamps requires 1 to 8 distinct timestamps".to_owned());
    }
    Ok(timestamps)
}

fn parse_args(
    args: &[String],
) -> Result<(String, String, String, PathBuf, Option<Vec<f64>>), String> {
    if args.len() < 2 || args[1] != "extract" {
        return Err("Usage: watch-short-videos extract URL [--analysis scan|combined|transcript|visual] [--mode fast|full] [--timestamps SEC,SEC,...] [--output DIR]".to_owned());
    }
    let mut url = None;
    let mut mode = "fast".to_owned();
    let mut analysis = "combined".to_owned();
    let mut output = PathBuf::from(".watch-short-videos-cache");
    let mut timestamps = None;
    let mut index = 2;
    while index < args.len() {
        match args[index].as_str() {
            "--mode" | "--analysis" | "--output" | "--timestamps" => {
                let key = args[index].as_str();
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| format!("{key} requires a value"))?;
                match key {
                    "--mode" => mode = value.clone(),
                    "--analysis" => analysis = value.clone(),
                    "--output" => output = PathBuf::from(value),
                    _ => timestamps = Some(parse_timestamp_list(value)?),
                }
            }
            value if value.starts_with('-') => return Err(format!("Unknown argument {value}")),
            value if url.is_none() => url = Some(value.to_owned()),
            value => return Err(format!("Unexpected argument {value}")),
        }
        index += 1;
    }
    Ok((
        url.ok_or("Missing video URL")?,
        mode,
        analysis,
        output,
        timestamps,
    ))
}

fn main() {
    let args = env::args().collect::<Vec<_>>();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("Usage: watch-short-videos extract URL [--analysis scan|combined|transcript|visual] [--mode fast|full] [--timestamps SEC,SEC,...] [--output DIR]\n\nScan reports ranked local media moments without transcribing or exporting frames. Extraction uses local yt-dlp, FFmpeg, ffprobe, and optional local Whisper.");
        return;
    }
    match parse_args(&args).and_then(|(url, mode, analysis, output, timestamps)| {
        execute(&url, &mode, &analysis, &output, timestamps.as_deref())
    }) {
        Ok(path) => println!("{}", path.display()),
        Err(error) => {
            eprintln!("Extraction failed: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_timestamped_vtt_and_decodes_text() {
        let cues =
            parse_vtt("WEBVTT\n\n00:00:00.100 --> 00:00:01.500\n<c>Hello &amp; Kumusta</c>\n");
        assert_eq!(
            cues,
            vec![Cue {
                start: 0.1,
                end: 1.5,
                text: "Hello & Kumusta".to_owned()
            }]
        );
    }

    #[test]
    fn parses_minute_format_and_ignores_invalid_cues() {
        let cues = parse_vtt(
            "WEBVTT\n\n00:01.250 --> 00:02.000\nHello\n\n00:03.000 --> 00:02.000\ninvalid\n",
        );
        assert_eq!(
            cues,
            vec![Cue {
                start: 1.25,
                end: 2.0,
                text: "Hello".to_owned()
            }]
        );
    }

    #[test]
    fn validates_hosts_without_accepting_spoofs() {
        assert_eq!(
            platform("https://www.facebook.com/reel/42").unwrap(),
            "facebook"
        );
        assert!(platform("https://facebook.com.evil.test/reel/42").is_err());
    }

    #[test]
    fn escapes_manifest_strings() {
        assert_eq!(json_string("a\nb\"c"), "\"a\\nb\\\"c\"");
    }
}
