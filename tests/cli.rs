// SPDX-License-Identifier: MIT
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

#[test]
fn desktop_launch_and_pins_via_cli() {
    let base = std::env::temp_dir().join(format!("lawn-dock-cli-{}", std::process::id()));
    let data = base.join("data");
    let config = base.join("config");
    fs::create_dir_all(data.join("applications")).unwrap();
    let marker = base.join("launched");
    // The harmless fixture exercises GIO's actual desktop-entry launch path.
    fs::write(
        data.join("applications/test.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Dock test launcher\nExec=/usr/bin/touch {}\n",
            marker.display()
        ),
    )
    .unwrap();
    let cli = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_lawn-dock"))
            .args(args)
            .env("XDG_DATA_HOME", &data)
            .env("XDG_DATA_DIRS", &data)
            .env("XDG_CONFIG_HOME", &config)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(cli(&["--version"]).contains("ru.medusium.lawn.Dock"));
    assert_eq!(cli(&["--list"]), "test.desktop\tDock test launcher\n");
    cli(&["--pin", "test.desktop"]);
    assert_eq!(cli(&["--pins"]), "test.desktop\n");
    cli(&["--launch", "test.desktop"]);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !Path::new(&marker).exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(marker.is_file(), "GIO did not launch the synthetic fixture");
    fs::write(
        data.join("applications/second.desktop"),
        "[Desktop Entry]\nType=Application\nName=Second\nExec=/usr/bin/true\n",
    )
    .unwrap();
    cli(&["--pin", "second.desktop"]);
    cli(&["--move-left", "second.desktop"]);
    assert_eq!(cli(&["--pins"]), "second.desktop\ntest.desktop\n");
    cli(&["--move-right", "second.desktop"]);
    assert_eq!(cli(&["--pins"]), "test.desktop\nsecond.desktop\n");
    cli(&["--unpin", "second.desktop"]);
    cli(&["--unpin", "test.desktop"]);
    assert!(cli(&["--pins"]).is_empty());
    let package = base.join("Package Name.bundle");
    fs::write(&package, b"not an actual package: test pinning only").unwrap();
    cli(&["--pin-bundle", package.to_str().unwrap()]);
    assert_eq!(cli(&["--pins"]), format!("{}\n", package.display()));
    cli(&["--unpin", package.to_str().unwrap()]);
    // Never ask a live MIME handler to execute or open the fixture.
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn material_selection_round_trips_and_preserves_pins_and_settings() {
    let base = std::env::temp_dir().join(format!("lawn-dock-material-cli-{}", std::process::id()));
    let path = base.join("medusium/ru.medusium.lawn.Dock.toml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original =
        "# keep\npinned = [\"first.desktop\"]\n[dock]\nglass_tint = 0.25\noverview = \"hide\"\n";
    fs::write(&path, original).unwrap();
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_lawn-dock"))
            .args(args)
            .env("XDG_CONFIG_HOME", &base)
            .output()
            .unwrap()
    };
    assert_eq!(cli(&["--material"]).stdout, b"glass\n");
    for material in ["frosted", "solid", "glass"] {
        assert!(cli(&["--material", material]).status.success());
        assert_eq!(
            cli(&["--material"]).stdout,
            format!("{material}\n").as_bytes()
        );
        assert_eq!(cli(&["--pins"]).stdout, b"first.desktop\n");
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(original));
        assert!(saved.contains(&format!("material = \"{material}\"")));
        let saved_before = fs::read(&path).unwrap();
        assert!(!cli(&["--material", "invalid"]).status.success());
        assert_eq!(fs::read(&path).unwrap(), saved_before);
    }
    assert!(cli(&["--unpin", "first.desktop"]).status.success());
    assert_eq!(cli(&["--material"]).stdout, b"glass\n");
    assert!(cli(&["--pins"]).stdout.is_empty());
    fs::write(&path, "[dock]\nmaterial = \"invalid\"\n").unwrap();
    assert!(!cli(&["--material"]).status.success());
    fs::write(&path, "dock = 1\n").unwrap();
    assert!(!cli(&["--material", "solid"]).status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), "dock = 1\n");
    fs::remove_dir_all(base).unwrap();
}
