use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn temporary_directory() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory =
        std::env::temp_dir().join(format!("wsv-rust-fixture-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn run_case(captions: &str, audio: &str) -> (Output, PathBuf) {
    run_analysis_case("transcript", captions, audio)
}

fn run_analysis_case(analysis: &str, captions: &str, audio: &str) -> (Output, PathBuf) {
    run_mode_case(analysis, "fast", captions, audio)
}

fn run_mode_case(analysis: &str, mode: &str, captions: &str, audio: &str) -> (Output, PathBuf) {
    let directory = temporary_directory();
    let output = directory.join("cache");
    let fixture = env!("CARGO_BIN_EXE_fixture-tool");
    let result = Command::new(env!("CARGO_BIN_EXE_watch-short-videos"))
        .args([
            "extract",
            "https://www.facebook.com/reel/42",
            "--analysis",
            analysis,
            "--mode",
            mode,
            "--output",
        ])
        .arg(&output)
        .env("WATCH_SHORT_VIDEOS_YT_DLP", fixture)
        .env("WATCH_SHORT_VIDEOS_FFPROBE", fixture)
        .env("WATCH_SHORT_VIDEOS_FFMPEG", fixture)
        .env("WATCH_SHORT_VIDEOS_WHISPER", fixture)
        .env("WSV_FIXTURE_CAPTIONS", captions)
        .env("WSV_FIXTURE_AUDIO", audio)
        .output()
        .unwrap();
    (result, directory)
}

fn run_scan_case(captions: &str, audio: &str, visual: &str) -> (Output, PathBuf, PathBuf) {
    run_scan_case_with_audio_signal(captions, audio, visual, "active")
}

fn run_scan_case_with_audio_signal(
    captions: &str,
    audio: &str,
    visual: &str,
    audio_signal: &str,
) -> (Output, PathBuf, PathBuf) {
    let directory = temporary_directory();
    let output = directory.join("cache");
    let marker = directory.join("whisper-called");
    let fixture = env!("CARGO_BIN_EXE_fixture-tool");
    let result = Command::new(env!("CARGO_BIN_EXE_watch-short-videos"))
        .args([
            "extract",
            "https://www.facebook.com/reel/scan-fixture",
            "--analysis",
            "scan",
            "--output",
        ])
        .arg(&output)
        .env("WATCH_SHORT_VIDEOS_YT_DLP", fixture)
        .env("WATCH_SHORT_VIDEOS_FFPROBE", fixture)
        .env("WATCH_SHORT_VIDEOS_FFMPEG", fixture)
        .env("WATCH_SHORT_VIDEOS_WHISPER", fixture)
        .env("WSV_FIXTURE_CAPTIONS", captions)
        .env("WSV_FIXTURE_AUDIO", audio)
        .env("WSV_FIXTURE_VIDEO", "present")
        .env("WSV_FIXTURE_VISUAL", visual)
        .env("WSV_FIXTURE_AUDIO_SIGNAL", audio_signal)
        .env("WSV_FIXTURE_WHISPER_MARKER", &marker)
        .output()
        .unwrap();
    (result, directory, marker)
}

fn run_selected_frames_case(timestamps: &str) -> (Output, PathBuf) {
    let directory = temporary_directory();
    let output = directory.join("cache");
    let fixture = env!("CARGO_BIN_EXE_fixture-tool");
    let result = Command::new(env!("CARGO_BIN_EXE_watch-short-videos"))
        .args([
            "extract",
            "https://www.facebook.com/reel/selected-fixture",
            "--analysis",
            "visual",
            "--timestamps",
            timestamps,
            "--output",
        ])
        .arg(&output)
        .env("WATCH_SHORT_VIDEOS_YT_DLP", fixture)
        .env("WATCH_SHORT_VIDEOS_FFPROBE", fixture)
        .env("WATCH_SHORT_VIDEOS_FFMPEG", fixture)
        .output()
        .unwrap();
    (result, directory)
}

#[test]
fn entry_point_prefers_creator_captions_and_keeps_transcript_manifest_shape() {
    let (result, directory) = run_case("creator", "present");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let manifest_path = String::from_utf8(result.stdout).unwrap().trim().to_owned();
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(manifest_path).unwrap()).unwrap();
    assert_eq!(manifest["analysis"], "transcript");
    assert!(manifest["frames"].as_array().unwrap().is_empty());
    assert_eq!(manifest["captions"]["source"], "creator");
    assert_eq!(manifest["captions"]["cues"][0]["start_seconds"], 0.1);
    assert!(manifest["audio_transcript"].is_null());
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn entry_point_uses_automatic_captions_after_creator_captions_are_missing() {
    let (result, directory) = run_case("automatic", "present");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(String::from_utf8(result.stdout).unwrap().trim()).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest["captions"]["source"], "automatic");
    assert!(manifest["audio_transcript"].is_null());
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn entry_point_falls_back_to_timestamped_local_transcription_without_frames() {
    let (result, directory) = run_case("none", "present");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(String::from_utf8(result.stdout).unwrap().trim()).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest["audio_transcript"]["source"], "local-whisper");
    assert_eq!(manifest["audio_transcript"]["language"], "tl");
    assert_eq!(
        manifest["audio_transcript"]["cues"][0]["start_seconds"],
        1.25
    );
    assert_eq!(
        manifest["audio_transcript"]["cues"][0]["text"],
        "Kumusta, this is Taglish."
    );
    assert!(manifest["frames"].as_array().unwrap().is_empty());
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn entry_point_preserves_visual_and_combined_modes() {
    let (visual, visual_dir) = run_analysis_case("visual", "creator", "present");
    assert!(
        visual.status.success(),
        "{}",
        String::from_utf8_lossy(&visual.stderr)
    );
    let visual_path = String::from_utf8(visual.stdout).unwrap().trim().to_owned();
    assert!(visual_path.ends_with("context-visual-fast.json"));
    let visual_manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(visual_path).unwrap()).unwrap();
    assert_eq!(visual_manifest["analysis"], "visual");
    assert_eq!(visual_manifest["frames"].as_array().unwrap().len(), 8);
    assert!(visual_manifest["captions"].is_null());
    assert!(visual_manifest["audio_transcript"].is_null());
    let _ = fs::remove_dir_all(visual_dir);

    let (full, full_dir) = run_mode_case("visual", "full", "none", "none");
    assert!(
        full.status.success(),
        "{}",
        String::from_utf8_lossy(&full.stderr)
    );
    let full_path = String::from_utf8(full.stdout).unwrap().trim().to_owned();
    assert!(full_path.ends_with("context-visual-full.json"));
    let full_manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(full_path).unwrap()).unwrap();
    assert_eq!(full_manifest["frames"].as_array().unwrap().len(), 24);
    let _ = fs::remove_dir_all(full_dir);

    let (combined, combined_dir) = run_analysis_case("combined", "none", "present");
    assert!(
        combined.status.success(),
        "{}",
        String::from_utf8_lossy(&combined.stderr)
    );
    let combined_path = String::from_utf8(combined.stdout)
        .unwrap()
        .trim()
        .to_owned();
    assert!(combined_path.ends_with("context-fast.json"));
    let combined_manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(combined_path).unwrap()).unwrap();
    assert_eq!(combined_manifest["analysis"], "combined");
    assert_eq!(combined_manifest["frames"].as_array().unwrap().len(), 8);
    assert_eq!(combined_manifest["audio_transcript"]["language"], "tl");
    let _ = fs::remove_dir_all(combined_dir);
}

#[test]
fn entry_point_reports_no_audio_when_captions_and_audio_are_missing() {
    let (result, directory) = run_case("none", "none");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let manifest: serde_json::Value = serde_json::from_slice(
        &fs::read(String::from_utf8(result.stdout).unwrap().trim()).unwrap(),
    )
    .unwrap();
    assert!(manifest["limitations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item == "The video has no audio stream to transcribe."));
    assert!(manifest["audio_transcript"].is_null());
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn scan_reports_static_dialogue_signals_without_transcribing_or_exporting_frames() {
    let (result, directory, marker) = run_scan_case("creator", "present", "static");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let path = String::from_utf8(result.stdout).unwrap().trim().to_owned();
    assert!(path.ends_with("context-scan-fast.json"));
    let bytes = fs::read(&path).unwrap();
    assert!(
        bytes.len() < 4096,
        "scan report grew to {} bytes",
        bytes.len()
    );
    let report: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(report["analysis"], "scan");
    assert_eq!(report["audio_stream"], "present");
    assert_eq!(report["video_stream"], "present");
    assert_eq!(report["speech_content"], "unknown_not_transcribed");
    assert_eq!(
        report["caption_tracks"]["creator_vtt"]["vtt_tracks_available"],
        true
    );
    assert_eq!(report["visual_scan"]["change_signal"], "low_change");
    assert!(
        report["visual_scan"]["visual_candidates"]
            .as_array()
            .unwrap()
            .len()
            <= 3
    );
    assert_eq!(
        report["visual_scan"]["visual_candidates"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        report["visual_scan"]["visual_candidates"][0]["reason_code"],
        "representative_low_motion"
    );
    assert_eq!(report["audio_candidates"]["basis"], "creator");
    assert_eq!(
        report["audio_candidates"]["candidates"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        report["audio_candidates"]["candidates"][0]["start_seconds"],
        0.1
    );
    assert!(report["frames"].as_array().unwrap().is_empty());
    assert!(report["audio_transcript"].is_null());
    assert!(report["captions"].is_null());
    assert!(!marker.exists(), "scan unexpectedly invoked Whisper");
    let jpgs = fs::read_dir(directory.join("cache"))
        .unwrap()
        .flat_map(|entry| fs::read_dir(entry.unwrap().path()).into_iter().flatten())
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "jpg"))
        .count();
    assert_eq!(jpgs, 0, "scan unexpectedly exported image frames");
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn scan_reports_silent_changing_visuals_and_mixed_signals() {
    let (silent, silent_dir, marker) = run_scan_case("none", "none", "changing");
    assert!(
        silent.status.success(),
        "{}",
        String::from_utf8_lossy(&silent.stderr)
    );
    let path = String::from_utf8(silent.stdout).unwrap().trim().to_owned();
    let report: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(report["audio_stream"], "absent");
    assert_eq!(report["speech_content"], "unknown_not_transcribed");
    assert_eq!(report["visual_scan"]["change_signal"], "changing");
    assert!(
        !report["visual_scan"]["change_candidate_timestamps_seconds"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(report["audio_candidates"]["status"], "no_audio_stream");
    assert!(!marker.exists());
    let _ = fs::remove_dir_all(silent_dir);

    let (mixed, mixed_dir, marker) = run_scan_case("automatic", "present", "changing");
    assert!(
        mixed.status.success(),
        "{}",
        String::from_utf8_lossy(&mixed.stderr)
    );
    let path = String::from_utf8(mixed.stdout).unwrap().trim().to_owned();
    let report: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(report["audio_stream"], "present");
    assert_eq!(
        report["caption_tracks"]["automatic_vtt"]["vtt_tracks_available"],
        true
    );
    assert_eq!(report["visual_scan"]["change_signal"], "changing");
    assert_eq!(report["audio_candidates"]["basis"], "automatic");
    assert!(!marker.exists());
    let _ = fs::remove_dir_all(mixed_dir);
}

#[test]
fn scan_keeps_ambiguous_speech_unknown_and_explicit_analysis_override_works() {
    let (scan, directory, marker) = run_scan_case("none", "present", "static");
    assert!(
        scan.status.success(),
        "{}",
        String::from_utf8_lossy(&scan.stderr)
    );
    let path = String::from_utf8(scan.stdout).unwrap().trim().to_owned();
    let report: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(report["speech_content"], "unknown_not_transcribed");
    assert_eq!(report["audio_candidates"]["basis"], "local_volume_scan");
    assert_eq!(report["audio_candidates"]["speech_content_verified"], false);
    let audio_candidates = report["audio_candidates"]["candidates"].as_array().unwrap();
    assert!(!audio_candidates.is_empty());
    assert!(audio_candidates.len() <= 3);
    for pair in audio_candidates.windows(2) {
        let left = pair[0]["timestamp_seconds"].as_f64().unwrap();
        let right = pair[1]["timestamp_seconds"].as_f64().unwrap();
        assert!(
            (left - right).abs() >= 8.0,
            "nearby audio candidates were not deduplicated"
        );
    }
    assert!(report.get("chosen_mode").is_none());
    assert!(report.get("selected_analysis").is_none());
    assert!(!marker.exists());
    let _ = fs::remove_dir_all(directory);

    let (override_result, override_dir) = run_analysis_case("transcript", "none", "present");
    assert!(
        override_result.status.success(),
        "{}",
        String::from_utf8_lossy(&override_result.stderr)
    );
    let path = String::from_utf8(override_result.stdout)
        .unwrap()
        .trim()
        .to_owned();
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(manifest["analysis"], "transcript");
    assert!(manifest["frames"].as_array().unwrap().is_empty());
    let _ = fs::remove_dir_all(override_dir);
}

#[test]
fn scan_marks_silent_audio_without_inventing_activity() {
    let (silent, directory, marker) =
        run_scan_case_with_audio_signal("none", "present", "static", "silent");
    assert!(
        silent.status.success(),
        "{}",
        String::from_utf8_lossy(&silent.stderr)
    );
    let path = String::from_utf8(silent.stdout).unwrap().trim().to_owned();
    let report: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(report["audio_stream"], "present");
    assert_eq!(
        report["audio_candidates"]["status"],
        "no_audible_activity_detected_at_scan_resolution"
    );
    assert!(report["audio_candidates"]["candidates"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(report["audio_candidates"]["speech_content_verified"], false);
    assert!(!marker.exists());
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn explicit_timestamps_extract_only_requested_candidate_frames() {
    let (result, directory) = run_selected_frames_case("0.5,1.5");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let path = String::from_utf8(result.stdout).unwrap().trim().to_owned();
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let frames = manifest["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0]["timestamp_seconds"], 0.5);
    assert_eq!(frames[1]["timestamp_seconds"], 1.5);
    assert!(frames
        .iter()
        .all(|frame| frame["path"].as_str().unwrap().contains("frame_at_")));
    let _ = fs::remove_dir_all(directory);
}
