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
    cli(&["--unpin", "test.desktop"]);
    assert!(cli(&["--pins"]).is_empty());
    fs::remove_dir_all(base).unwrap();
}
