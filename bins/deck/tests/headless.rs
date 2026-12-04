//! Headless renders of the deck shell, each in its own data dir (specs/01-pairing.md, UI).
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
            app.wait_for("text:Expires in 5 min. One use.")?;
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

/// specs/01-pairing.md, UI rules 9–12: the latest worker is active on start; a press on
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

/// specs/01-pairing.md, UI rule 13: each worker keeps its own tabs. A switch hides the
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

/// specs/01-pairing.md, UI rule 10: a press on the active entry changes nothing; an open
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

/// specs/10-settings.md, rules 17–18 and 29: `⌘,` opens Settings as a tab; a Home relay
/// submitted there is stored and applies live (the link tests and registers at it); `none`
/// stops it again.
#[test]
fn a_relay_change_applies_live() -> Result<(), Box<dyn Error>> {
    in_data_dir("a_relay_change_applies_live", &[], || {
        let mut app = start()?;
        app.press_key("mod+,")?;
        app.wait_for("role:tab[settings]")?;
        app.wait_for("text:relay none · direct only")?;
        app.clear("label:Home relay")?;
        app.type_text("label:Home relay", "udp://127.0.0.1:9")?;
        app.submit("label:Home relay")?;
        app.wait_for("text:registering")?;
        app.wait_for("text:— (not registered)")?;
        app.wait_for("text:modified · default none")?;
        let stored = stored()?;
        assert!(stored.contains("udp://127.0.0.1:9"), "stored={stored}");
        // The link holds the new home: the test times out there (no home: `link.no_home`).
        app.press("role:button[Test relay]")?;
        app.wait_for_within("text:failed · relay.timeout", Duration::from_secs(10))?;
        app.clear("label:Home relay")?;
        app.type_text("label:Home relay", "none")?;
        app.submit("label:Home relay")?;
        app.wait_for("text:relay none · direct only")?;
        Ok(())
    })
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

/// A Home relay being typed survives a workspace change: the Settings view is not rebuilt.
#[test]
fn a_workspace_change_keeps_the_settings_draft() -> Result<(), Box<dyn Error>> {
    in_data_dir("a_workspace_change_keeps_the_settings_draft", &[], || {
        let mut app = start()?;
        app.press_key("mod+,")?;
        app.wait_for("text:relay none · direct only")?;
        app.clear("label:Home relay")?;
        app.type_text("label:Home relay", "udp://typing")?;
        app.press("role:tab[settings]")?;
        app.press_key("mod+,")?;
        app.wait_for("text:Connectivity")?;
        let draft = app.screen().input_text("label:Home relay");
        assert_eq!(draft?, Some("udp://typing"));
        Ok(())
    })
}

/// specs/09-keyboard.md › Settings: `⌘⇧S` toggles the scope; an edit then writes to `This
/// deck`.
#[test]
fn mod_shift_s_toggles_the_scope() -> Result<(), Box<dyn Error>> {
    in_data_dir("mod_shift_s_toggles_the_scope", &[], || {
        let mut app = start()?;
        app.press_key("mod+,")?;
        app.wait_for("text:relay none · direct only")?;
        app.press_key("mod+shift+s")?;
        app.clear("label:Home relay")?;
        app.type_text("label:Home relay", "udp://127.0.0.1:9")?;
        app.submit("label:Home relay")?;
        app.wait_for("text:registering")?;
        let stored = stored()?;
        assert!(stored.contains("[device]"), "stored={stored}");
        assert!(!stored.contains("[user]"), "stored={stored}");
        Ok(())
    })
}

/// Rule 29a: the direct switch applies live and is stored.
#[test]
fn the_direct_switch_applies_live() -> Result<(), Box<dyn Error>> {
    in_data_dir("the_direct_switch_applies_live", &[], || {
        let mut app = start()?;
        app.press_key("mod+,")?;
        app.wait_for("text:relay none · direct only")?;
        app.press("role:switch[Upgrade to direct path]")?;
        app.wait_for("text:modified · default true")?;
        let stored = stored()?;
        assert!(stored.contains("direct = false"), "stored={stored}");
        Ok(())
    })
}

/// Rule 31: Re-pin removes the current relay's pin from the file and the Relay id row.
#[test]
fn re_pin_removes_the_pin() -> Result<(), Box<dyn Error>> {
    const SETTINGS: &str = "[user]\nlattice.connectivity.relay = \"udp://127.0.0.1:9\"\n\
        [device.lattice.connectivity.relay_id]\n\"127.0.0.1:9\" = \
        \"8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c\"\n";
    in_data_dir(
        "re_pin_removes_the_pin",
        &[("settings.toml", SETTINGS)],
        || {
            let mut app = start()?;
            app.press_key("mod+,")?;
            app.wait_for("text:8a88…6f5c")?;
            app.press("role:button[Re-pin]")?;
            app.wait_for_gone("text:8a88…6f5c", Duration::from_secs(5))?;
            let stored = stored()?;
            assert!(!stored.contains("8a88e3dd"), "stored={stored}");
            Ok(())
        },
    )
}
