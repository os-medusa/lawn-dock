// SPDX-License-Identifier: MIT
use lawn_dock::{APP_ID, Catalog, Pins, config_path, launch};
use std::{env, io};

#[cfg(feature = "gui")]
mod preview;

fn main() {
    if let Err(error) = run() {
        eprintln!("lawn-dock: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--version" => println!("{APP_ID} {}", env!("CARGO_PKG_VERSION")),
        [flag] if flag == "--help" => println!(
            "Lawn Dock\n  --dock              open a native layer-shell launcher (default)\n  --preview           open an ordinary GPUI preview / pin manager\n  --list              list launchable desktop entries\n  --pins              list persistent pinned desktop IDs\n  --pin ID            pin a desktop ID\n  --unpin ID          unpin a desktop ID\n  --launch ID         launch via GIO\n  --version"
        ),
        [flag] if flag == "--list" => {
            for app in Catalog::discover().applications() {
                println!("{}\t{}", app.id, app.name.replace(['\r', '\n', '\t'], " "));
            }
        }
        [flag] if flag == "--pins" => {
            for id in Pins::load(&config_path()?)?.ids() {
                println!("{id}");
            }
        }
        [flag, id] if flag == "--pin" || flag == "--unpin" => {
            let path = config_path()?;
            let mut pins = Pins::load(&path)?;
            if flag == "--pin" {
                if Catalog::discover().get(id).is_none() {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        format!("Desktop entry not found: {id}"),
                    )
                    .into());
                }
                pins.pin(id);
            } else {
                pins.unpin(id);
            }
            pins.save(&path)?;
        }
        [flag, id] if flag == "--launch" => {
            let catalog = Catalog::discover();
            let app = catalog.get(id).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("Desktop entry not found: {id}"),
                )
            })?;
            if !launch(app)?.wait()?.success() {
                return Err(io::Error::other("GIO launch request failed").into());
            }
        }
        [] | [_] if args.is_empty() || args == ["--dock"] || args == ["--preview"] => {
            #[cfg(feature = "gui")]
            preview::run(
                Catalog::discover(),
                Pins::load(&config_path()?)?,
                config_path()?,
                args != ["--preview"],
            );
            #[cfg(not(feature = "gui"))]
            return Err(io::Error::other("Built without GUI support").into());
        }
        _ => return Err(io::Error::other("Unknown arguments; see --help").into()),
    }
    Ok(())
}
