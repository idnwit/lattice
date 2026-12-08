//! Headless renders of the deck shell, each in its own data dir (specs/core/01-connectivity.md, UI).
//!
//! `DeckApp` reads `LATTICE_DATA_DIR`. Setting it in-process is `unsafe` (edition 2024), so
//! each test reruns this binary for itself with the variable set ([`in_data_dir`]).

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use lattice_deck::DeckApp;
use nsh_core::prelude::px;
use nsh_engine::{App, EngineConfig, Root};
use nsh_testing::Headless;

/// Set in the rerun child: the test body runs there.
const CHILD_ENV: &str = "LATTICE_DECK_TEST_CHILD";
/// A worker list line: `<node id> <contact> <name>` (any valid key, a direct contact).
const WORKER_LINE: &str =
    "8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c 10.0.0.2:7441 build-01\n";

/// Two worker list lines; `gpu-02`, paired last, is active on start.
const TWO_WORKERS: &str = "8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c 10.0.0.2:7441 build-01\n\
    d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a 10.0.0.3:7441 gpu-02\n";

/// Runs `test` in a child process with a fresh data dir; `seed` writes `(path, text)` files
/// under `deck/` first.
fn in_data_dir(
    name: &str,
    seed: &[(&str, &str)],
    test: fn() -> Result<(), Box<dyn Error>>,
) -> Result<(), Box<dyn Error>> {
    if std::env::var_os(CHILD_ENV).is_some() {
        return test();
    }
    let dir: PathBuf =
        std::env::temp_dir().join(format!("lattice-deck-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(dir.join("deck"))?;
    for (path, text) in seed {
        std::fs::write(dir.join("deck").join(path), text)?;
    }
    let out = std::process::Command::new(std::env::current_exe()?)
        .args([name, "--exact", "--nocapture"])
        .env(CHILD_ENV, "1")
        .env("LATTICE_DATA_DIR", &dir)
        .output()?;
    drop(std::fs::remove_dir_all(&dir));
    let log = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || !log.contains("1 passed") {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{name} failed in its child:\n{log}\n{err}").into());
    }
    Ok(())
}

fn start() -> Result<Headless, Box<dyn Error>> {
    let mut config = EngineConfig::new(App::Rust(Root::of::<DeckApp>()));
    config.viewport = nsh_core::Size::new(px(1440.0), px(900.0));
    let mut app = Headless::start(config)?;
    app.first_render()?;
    Ok(app)
}

#[test]
fn without_a_paired_worker_the_workspace_offers_add_worker() -> Result<(), Box<dyn Error>> {
    in_data_dir(
        "without_a_paired_worker_the_workspace_offers_add_worker",
        &[],
        || {
            let mut app = start()?;
            app.wait_for("text:No worker yet.")?;
            app.wait_for("text:no worker")?;
            app.press("role:button[Add worker] >> nth=1")?;
            app.wait_for("role:dialog[Add worker]")?;
            app.wait_for("label:Connect info")?;
            app.type_text("label:Connect info", "nope!")?;
            app.press("role:button[Add]")?;
            app.wait_for("text:pair.invalid_code")?;
            app.press_key("escape")?;
            app.wait_for_gone("role:dialog[Add worker]", Duration::from_secs(2))?;
            Ok(())
        },
    )
}

#[test]
fn a_paired_worker_shows_on_the_rail_and_the_app_picker_opens() -> Result<(), Box<dyn Error>> {
    in_data_dir(
        "a_paired_worker_shows_on_the_rail_and_the_app_picker_opens",
        &[("workers", WORKER_LINE)],
        || {
            let mut app = start()?;
            app.wait_for("role:tab[B1]")?;
            app.wait_for("label:App picker")?;
            app.wait_for("role:button[Terminal]")?;
            Ok(())
        },
    )
}

/// specs/core/01-connectivity.md, UI rules 9–12: the latest worker is active on start; a press on
/// another rail entry makes it active, selected, and the one the link dials.
#[test]
fn a_rail_press_switches_the_active_worker() -> Result<(), Box<dyn Error>> {
    in_data_dir(
        "a_rail_press_switches_the_active_worker",
        &[("workers", TWO_WORKERS)],
        || {
            let mut app = start()?;
            app.wait_for("text:/^gpu-02 · /")?;
            assert!(app.screen().selected("role:tab[G2]")?);
            assert!(!app.screen().selected("role:tab[B1]")?);
            app.press("role:tab[B1]")?;
            app.wait_for("text:/^build-01 · /")?;
            assert!(app.screen().selected("role:tab[B1]")?);
            assert!(!app.screen().selected("role:tab[G2]")?);
            Ok(())
        },
    )
}

/// specs/core/01-connectivity.md, UI rule 13: each worker keeps its own tabs. A switch hides the
/// old worker's tabs and brings them back when it turns active again. With no worker
/// reachable each create fails, so each tab stays as a failed pane.
#[test]
fn a_switch_keeps_each_workers_tabs() -> Result<(), Box<dyn Error>> {
    in_data_dir(
        "a_switch_keeps_each_workers_tabs",
        &[("workers", TWO_WORKERS)],
        || {
            let mut app = start()?;
            app.wait_for("text:/^gpu-02 · /")?;
            app.press("role:button[Terminal]")?;
            app.wait_for("role:tab[terminal]")?;
            app.press("role:tab[B1]")?;
            app.wait_for("text:/^build-01 · /")?;
            app.wait_for_gone("role:tab[terminal]", Duration::from_secs(2))?;
            app.press("role:button[Echo]")?;
            app.wait_for("role:tab[echo]")?;
            app.press("role:tab[G2]")?;
            app.wait_for("text:/^gpu-02 · /")?;
            app.wait_for("role:tab[terminal]")?;
            app.wait_for_gone("role:tab[echo]", Duration::from_secs(2))?;
            app.press("role:tab[B1]")?;
            app.wait_for("role:tab[echo]")?;
            app.wait_for_gone("role:tab[terminal]", Duration::from_secs(2))?;
            Ok(())
        },
    )
}

/// specs/core/01-connectivity.md, UI rule 10: a press on the active entry changes nothing; an open
/// Settings tab stays.
#[test]
fn a_press_on_the_active_entry_keeps_settings_open() -> Result<(), Box<dyn Error>> {
    in_data_dir(
        "a_press_on_the_active_entry_keeps_settings_open",
        &[("workers", TWO_WORKERS)],
        || {
            let mut app = start()?;
            app.press_key("mod+,")?;
            app.wait_for("text:Connectivity")?;
            app.wait_for("text:/^gpu-02 · /")?;
            app.press("role:tab[G2]")?;
            let gone = app.wait_for_gone("text:Connectivity", Duration::from_secs(1));
            assert!(gone.is_err(), "Settings closed");
            assert!(app.screen().selected("role:tab[settings]")?);
            assert!(app.screen().selected("role:tab[G2]")?);
            Ok(())
        },
    )
}

/// The stored `deck/settings.toml`.
fn stored() -> Result<String, Box<dyn Error>> {
    let dir = std::env::var_os("LATTICE_DATA_DIR").ok_or("no data dir")?;
    Ok(std::fs::read_to_string(
        PathBuf::from(dir).join("deck/settings.toml"),
    )?)
}

/// Rule 17: the gear at the rail bottom opens the same tab; a second open focuses it.
#[test]
fn the_rail_gear_opens_settings() -> Result<(), Box<dyn Error>> {
    in_data_dir("the_rail_gear_opens_settings", &[], || {
        let mut app = start()?;
        app.press("role:button[Settings]")?;
        app.wait_for("role:tab[settings]")?;
        app.wait_for("text:Connectivity")?;
        app.press_key("mod+,")?;
        app.wait_for("role:tab[settings]")?;
        Ok(())
    })
}

/// specs/ui/keyboard.md › Settings: `⌘⇧S` toggles the scope; an edit then writes to `This
/// deck`.
#[test]
fn mod_shift_s_toggles_the_scope() -> Result<(), Box<dyn Error>> {
    in_data_dir("mod_shift_s_toggles_the_scope", &[], || {
        let mut app = start()?;
        app.press_key("mod+,")?;
        app.wait_for("text:Not synced yet")?;
        app.press_key("mod+shift+s")?;
        app.wait_for("text:Overrides User on this deck only")?;
        app.press("role:switch[Upgrade to direct path]")?;
        app.wait_for("text:modified · default true")?;
        let stored = stored()?;
        assert!(stored.contains("[device]"), "stored={stored}");
        assert!(!stored.contains("[user]"), "stored={stored}");
        Ok(())
    })
}

/// Connectivity (deck): the direct switch applies live and is stored.
#[test]
fn the_direct_switch_applies_live() -> Result<(), Box<dyn Error>> {
    in_data_dir("the_direct_switch_applies_live", &[], || {
        let mut app = start()?;
        app.press_key("mod+,")?;
        app.wait_for("text:Upgrade to direct path")?;
        app.press("role:switch[Upgrade to direct path]")?;
        app.wait_for("text:modified · default true")?;
        let stored = stored()?;
        assert!(stored.contains("direct = false"), "stored={stored}");
        Ok(())
    })
}

/// D66, rules 29a and 31b: an old `relay` key and `relay_id` map in the file are ignored, the
/// page has no relay rows, and the file is not rewritten by reading it.
#[test]
fn an_old_relay_key_and_map_are_ignored() -> Result<(), Box<dyn Error>> {
    const SETTINGS: &str = "[user]\nlattice.connectivity.relay = \"udp://127.0.0.1:9\"\n\
        [device.lattice.connectivity.relay_id]\n\"127.0.0.1:9\" = \
        \"8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c\"\n";
    in_data_dir(
        "an_old_relay_key_and_map_are_ignored",
        &[("settings.toml", SETTINGS)],
        || {
            let mut app = start()?;
            app.press_key("mod+,")?;
            app.wait_for("text:Upgrade to direct path")?;
            for gone in [
                "label:Home relay",
                "text:8a88…6f5c",
                "role:button[Re-pin]",
                "role:button[Test relay]",
            ] {
                assert_eq!(app.screen().count(gone)?, 0, "case={gone}");
            }
            assert_eq!(stored()?, SETTINGS, "reading writes nothing");
            Ok(())
        },
    )
}
