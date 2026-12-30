// SPDX-License-Identifier: MIT
use lawn_dock::{
    APP_ID, Catalog, Pins, config_path, launch, material::MaterialPreset, preferences::DockPrefs,
};
use std::{env, io};

#[cfg(feature = "native-tasks")]
mod dock_layout;
#[cfg(feature = "native-tasks")]
mod dock_menu;
#[cfg(feature = "native-tasks")]
mod dock_view;
#[cfg(feature = "native-tasks")]
mod launcher_dispatch;
#[cfg(feature = "native-tasks")]
mod launchpad;
#[cfg(feature = "native-tasks")]
mod native_dock;
#[cfg(feature = "native-tasks")]
mod presentation_gate;
#[cfg(feature = "gui")]
mod preview;
#[cfg(feature = "gui")]
mod services;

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
            "Lawn Dock\n  --dock              open a native layer-shell launcher (default)\n  --preview           open an ordinary GPUI pin manager\n  --list              list launchable applications and Bundles\n  --pins              list persistent pins\n  --material          show current material\n  --material NAME     choose glass, frosted, solid\n  --pin ID            pin an installed application\n  --pin-bundle PATH   pin an explicitly selected absolute .bundle file\n  --unpin ID          unpin an application\n  --move-left ID      move a pin left\n  --move-right ID     move a pin right\n  --launch ID         request application launch\n  --version"
        ),
        [flag] if flag == "--list" => {
            for (id, app) in Catalog::discover()?.applications() {
                println!("{}\t{}", id, app.name.replace(['\r', '\n', '\t'], " "));
            }
        }
        [flag] if flag == "--material" => {
            println!("{}", DockPrefs::load(&config_path()?)?.material.name());
        }
        [flag, name] if flag == "--material" => {
            let material = MaterialPreset::parse(name).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Expected glass, frosted or solid",
                )
            })?;
            DockPrefs::set_material(&config_path()?, material)?;
        }
        [flag] if flag == "--pins" => {
            for id in Pins::load(&config_path()?)?.ids() {
                println!("{id}");
            }
        }
        [flag, id]
            if flag == "--pin"
                || flag == "--unpin"
                || flag == "--move-left"
                || flag == "--move-right" =>
        {
            if flag == "--pin" && Catalog::discover()?.get(id).is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("Application not found: {id}"),
                )
                .into());
            }
            Pins::edit(&config_path()?, |pins| match flag.as_str() {
                "--pin" => {
                    pins.pin(id);
                }
                "--unpin" => {
                    pins.unpin(id);
                }
                "--move-left" => {
                    pins.move_by(id, -1);
                }
                _ => {
                    pins.move_by(id, 1);
                }
            })?;
        }
        [flag, path] if flag == "--pin-bundle" => {
            let id = lawn_dock::package_pin(path)?;
            Pins::edit(&config_path()?, |pins| {
                pins.pin(&id);
            })?;
        }
        [flag, id] if flag == "--launch" && lawn_dock::is_package_pin(id) => {
            if !lawn_dock::launch_package(id)?.wait()?.success() {
                return Err(io::Error::other("Bundle MIME handler request failed").into());
            }
        }
        [flag, id] if flag == "--launch" => {
            let catalog = Catalog::discover()?;
            let app = catalog.get(id).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("Application not found: {id}"),
                )
            })?;
            if !launch(app)?.wait()?.success() {
                return Err(io::Error::other("Application launch request failed").into());
            }
        }
        [] | [_] if args.is_empty() || args == ["--dock"] || args == ["--preview"] => {
            #[cfg(feature = "gui")]
            {
                let pins = Pins::load(&config_path()?)?;
                let path = config_path()?;
                if args == ["--preview"] {
                    preview::run(pins, path, false);
                } else {
                    #[cfg(feature = "native-tasks")]
                    native_dock::run(pins, path);
                    #[cfg(not(feature = "native-tasks"))]
                    return Err(io::Error::other(
                        "Native task support is not built; use --preview",
                    )
                    .into());
                }
            }
            #[cfg(not(feature = "gui"))]
            return Err(io::Error::other("Built without GUI support").into());
        }
        _ => return Err(io::Error::other("Unknown arguments; see --help").into()),
    }
    Ok(())
}
