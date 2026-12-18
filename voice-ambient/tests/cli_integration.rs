use std::process::Command;

fn bin(name: &str) -> &'static str {
    match name {
        "voice-input" => env!("CARGO_BIN_EXE_voice-input"),
        "voice-ambient" => env!("CARGO_BIN_EXE_voice-ambient"),
        "voice-wizard" => env!("CARGO_BIN_EXE_voice-wizard"),
        "audio-test" => env!("CARGO_BIN_EXE_audio-test"),
        _ => panic!("unknown binary {name}"),
    }
}

#[test]
fn voice_input_help_and_validation_reject_hostile_args() {
    let help = Command::new(bin("voice-input"))
        .arg("--help")
        .output()
        .expect("run voice-input --help");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("Push-to-talk"));

    for bad_model in ["../etc/passwd", "-evil", "bad/name", "a..b"] {
        let out = Command::new(bin("voice-input"))
            .args(["--model", bad_model])
            .output()
            .expect("run voice-input with bad model");
        assert!(
            !out.status.success(),
            "voice-input must reject model {bad_model}"
        );
    }

    // Reject directory as --model-path
    let dir_model = Command::new(bin("voice-input"))
        .args(["--model-path", "/tmp"])
        .output()
        .expect("run voice-input --model-path /tmp");
    assert!(!dir_model.status.success());

    // Reject directory as --db in ambient mode up front
    let dir_db = Command::new(bin("voice-input"))
        .args(["--mode", "ambient", "--db", "/tmp"])
        .output()
        .expect("run voice-input --mode ambient --db /tmp");
    assert!(!dir_db.status.success());

    // Reject invalid --lang and out-of-range --silence-ms
    for bad_lang in ["EN", "english", "en;id", "12"] {
        let out = Command::new(bin("voice-input"))
            .args(["--lang", bad_lang])
            .output()
            .expect("run voice-input bad lang");
        assert!(!out.status.success(), "must reject --lang {bad_lang}");
    }
    for bad_ms in ["50", "99999"] {
        let out = Command::new(bin("voice-input"))
            .args(["--silence-ms", bad_ms])
            .output()
            .expect("run voice-input bad silence-ms");
        assert!(!out.status.success(), "must reject --silence-ms {bad_ms}");
    }
    let conflict = Command::new(bin("voice-input"))
        .args(["--auto-stop", "--no-auto-stop"])
        .output()
        .expect("run voice-input conflicting flags");
    assert!(!conflict.status.success());
}

#[test]
fn voice_ambient_help_and_validation_reject_hostile_args() {
    let help = Command::new(bin("voice-ambient"))
        .arg("--help")
        .output()
        .expect("run voice-ambient --help");
    assert!(help.status.success());

    let bad_model = Command::new(bin("voice-ambient"))
        .args(["--model", "../escape"])
        .output()
        .expect("run voice-ambient bad model");
    assert!(!bad_model.status.success());

    let dir_db = Command::new(bin("voice-ambient"))
        .args(["--db", "/tmp"])
        .output()
        .expect("run voice-ambient --db /tmp");
    assert!(!dir_db.status.success());

    let missing_mp = Command::new(bin("voice-ambient"))
        .args(["--model-path", "/nonexistent/ggml-nope.bin"])
        .output()
        .expect("run voice-ambient missing model-path");
    assert!(!missing_mp.status.success());

    let bad_lang = Command::new(bin("voice-ambient"))
        .args(["--lang", "BAD!"])
        .output()
        .expect("run voice-ambient bad lang");
    assert!(!bad_lang.status.success());

    let save_conflict = Command::new(bin("voice-ambient"))
        .args(["--no-save", "--save"])
        .output()
        .expect("run voice-ambient conflicting save flags");
    assert!(!save_conflict.status.success());
}

#[test]
fn audio_test_help_and_bounds_validation() {
    let help = Command::new(bin("audio-test"))
        .arg("--help")
        .output()
        .expect("run audio-test --help");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("Usage: audio-test"));

    for bad_secs in ["0", "61", "999999", "notanumber"] {
        let out = Command::new(bin("audio-test"))
            .args(["pipewire", bad_secs])
            .output()
            .expect("run audio-test bad duration");
        assert!(
            !out.status.success(),
            "audio-test must reject duration {bad_secs}"
        );
    }
}
