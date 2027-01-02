//! Opt-in development app. It registers only sandbox commands, never production app commands.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use solmarin_desktop::catalog::Catalog;
use solmarin_desktop::ipc::dto::DeviceInternalsDto;
use solmarin_desktop::virtual_device::{Sandbox, Snapshot};

struct State(Mutex<Sandbox>);

#[tauri::command]
fn virtual_snapshot(state: tauri::State<'_, State>) -> Result<Snapshot, String> {
    state
        .0
        .lock()
        .map(|sandbox| sandbox.snapshot())
        .map_err(|_| "Virtual device unavailable".into())
}

/// Same name and shape as the shipping app's command, so the Device internals card is reused as is.
#[tauri::command]
fn get_device_internals(state: tauri::State<'_, State>) -> Result<DeviceInternalsDto, String> {
    state
        .0
        .lock()
        .map(|mut sandbox| sandbox.device_internals())
        .map_err(|_| "Virtual device unavailable".into())
}

#[tauri::command]
fn virtual_input(
    control: String,
    generation: u32,
    state: tauri::State<'_, State>,
) -> Result<(), String> {
    state
        .0
        .lock()
        .map_err(|_| "Virtual device unavailable")?
        .input_for_generation(&control, generation)
}

#[tauri::command]
fn virtual_connection(action: String, state: tauri::State<'_, State>) -> Result<(), String> {
    state
        .0
        .lock()
        .map_err(|_| "Virtual device unavailable")?
        .connection(&action)
}

fn settle(sandbox: &mut Sandbox, duration: Duration) -> Result<(), String> {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        sandbox.tick();
        if let Some(error) = sandbox.snapshot().error {
            return Err(error);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

fn wait_for(
    sandbox: &mut Sandbox,
    description: &str,
    ready: impl Fn(&Snapshot) -> bool,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        sandbox.tick();
        let snapshot = sandbox.snapshot();
        if let Some(error) = snapshot.error {
            return Err(error);
        }
        if ready(&snapshot) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "Timed out waiting for {description}: state={}, detents={}, volume={}, media={}",
                snapshot.connection_state,
                snapshot.detents,
                snapshot.volume,
                snapshot.media_triggers
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Asks for the Device internals card's data until the modelled device has answered with figures.
fn wait_for_internals(sandbox: &mut Sandbox) -> Result<DeviceInternalsDto, String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        sandbox.tick();
        if let Some(error) = sandbox.snapshot().error {
            return Err(error);
        }
        let internals = sandbox.device_internals();
        if internals
            .snapshot
            .as_ref()
            .is_some_and(|s| s.compose_ms.is_some() && s.fps.is_some())
        {
            return Ok(internals);
        }
        if Instant::now() >= deadline {
            return Err("Timed out waiting for the device internals".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn smoke(mut sandbox: Sandbox, output: PathBuf) -> Result<(), String> {
    wait_for(&mut sandbox, "firmware handshake/frame", |s| {
        s.connected && s.frame.is_some()
    })?;
    let initial = sandbox.snapshot();
    // Knob to fake volume, as the desktop sees it: how long each detent takes on this board's model.
    let mut latencies = Vec::new();
    for detents in 1..=3 {
        let sent = Instant::now();
        sandbox.input("clockwise")?;
        wait_for(&mut sandbox, "exact detent/volume result", |s| {
            s.detents == detents && s.volume == 50 + detents as u8 * 2
        })?;
        latencies.push(sent.elapsed());
    }
    let slowest = latencies.iter().max().copied().unwrap_or_default();
    if slowest >= Duration::from_secs(1) {
        return Err(format!("A detent took {slowest:?} to reach the volume"));
    }
    // A live value takes the whole screen as the Volume view: the 270 degree gauge (centre (120, 128),
    // centre line 89 px out, from 5/8 turn clockwise) has a solid accent fill up to the observed 56%
    // (a hollow preview would leave the centre line the track colour) and the track beyond it.
    let accent = solmarin_model::Rgb565::from_rgb888(0x4f, 0xc3, 0xf7).raw();
    let on_gauge = |frame: &[u16], fraction: f64| {
        let turns = 5.0 / 8.0 + 0.75 * fraction;
        let angle = turns * std::f64::consts::TAU;
        let x = (120.0 + 89.0 * angle.sin()).round() as usize;
        let y = (128.0 - 89.0 * angle.cos()).round() as usize;
        frame[y * 240 + x]
    };
    wait_for(&mut sandbox, "confirmed firmware volume pixels", |s| {
        s.frame.as_ref().is_some_and(|frame| {
            [0.04, 0.2, 0.4, 0.5]
                .iter()
                .all(|f| on_gauge(frame, *f) == accent)
                && [0.62, 0.8, 0.95]
                    .iter()
                    .all(|f| on_gauge(frame, *f) != accent)
        })
    })?;
    // Rotary ownership must expire before the independent knob press begins.
    settle(&mut sandbox, Duration::from_millis(300))?;
    sandbox.input("press")?;
    settle(&mut sandbox, Duration::from_millis(120))?;
    sandbox.input("release")?;
    wait_for(&mut sandbox, "confirmed output mute", |s| {
        s.muted == Some(true)
    })?;
    settle(&mut sandbox, Duration::from_millis(250))?;
    let result = sandbox.snapshot();
    if result.muted != Some(true)
        || result.media_triggers != 0
        || result.detents != 3
        || result.volume != 56
    {
        return Err(format!(
            "Expected volume56, three detents, output muted and no media trigger; got {}, {}, {}",
            result.volume, result.detents, result.media_triggers
        ));
    }
    // The Device internals card reads the modelled chip figures through the same session path.
    let internals = wait_for_internals(&mut sandbox)?;
    let chip = internals
        .snapshot
        .as_ref()
        .ok_or("Device internals missing")?;
    // What the selected board must read back through the app's own projections: the UI chip token,
    // flash size and silicon revision (the C3 reports one, the RP2040 does not), and the identity's
    // product and board names, which the catalog owns.
    let board_id = solmarin_desktop::virtual_device::virtual_board();
    let (chip_model, flash, revision) = match board_id.as_str() {
        "rp2040-zero" => ("rp2040", 2 << 20, None),
        _ => ("esp32c3", 4 << 20, Some((0, 4))),
    };
    if !internals.connected
        || !internals.supported
        || chip.chip_model != Some(chip_model)
        || chip.flash_total_bytes != Some(flash)
        || chip.chip_revision.map(|r| (r.major, r.minor)) != revision
        || chip.busy_percent.is_none()
        || !chip.compose_ms.is_some_and(|ms| (20..=200).contains(&ms))
    {
        return Err(format!("Unexpected device internals: {internals:?}"));
    }
    let product = Catalog::embedded()
        .product("capstan")
        .ok_or("The simulator product is not in the catalog")?;
    let board = product
        .boards
        .iter()
        .find(|board| board.id == board_id)
        .ok_or("The virtual board is not in the simulator product")?;
    let identity = sandbox.device_identity().ok_or("Device identity missing")?;
    if identity.product != product.display_name
        || identity.board != board.display_name
        || !identity.known
    {
        return Err(format!("Unexpected device identity: {identity:?}"));
    }
    let frame = result.frame.ok_or("Firmware frame missing")?;
    if Some(&frame) == initial.frame.as_ref() {
        return Err("Firmware frame did not change".into());
    }
    let mut ppm = b"P6\n240 240\n255\n".to_vec();
    for pixel in frame {
        ppm.extend_from_slice(&[
            ((pixel >> 11 & 31) * 255 / 31) as u8,
            ((pixel >> 5 & 63) * 255 / 63) as u8,
            ((pixel & 31) * 255 / 31) as u8,
        ]);
    }
    std::fs::write(output, ppm).map_err(|error| error.to_string())?;
    println!("PASS SOLMARIN-VIRTUAL-DEVICE: real firmware handshake, three raw detents (slowest {} ms) → fake volume56, raw press/release → confirmed fake output mute; modelled device internals and identity read back; firmware frame captured. Simulated device/OS, real elapsed time; no physical evidence.", slowest.as_millis());
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let runner = PathBuf::from(
        args.next()
            .ok_or("usage: virtual_device <runner> [--smoke <frame.ppm> | --connection-smoke | --desktop-smoke | --recovery-smoke | --presence-smoke | --endurance-smoke]")?,
    );
    let mut connection_smoke = false;
    let mut desktop_smoke = false;
    let mut recovery_smoke = false;
    let mut presence_smoke = false;
    let mut endurance_smoke = false;
    let smoke_output = match args.next() {
        None => None,
        Some(flag) if flag == "--connection-smoke" => {
            connection_smoke = true;
            None
        }
        Some(flag) if flag == "--desktop-smoke" => {
            desktop_smoke = true;
            None
        }
        Some(flag) if flag == "--recovery-smoke" => {
            recovery_smoke = true;
            None
        }
        Some(flag) if flag == "--presence-smoke" => {
            presence_smoke = true;
            None
        }
        Some(flag) if flag == "--endurance-smoke" => {
            endurance_smoke = true;
            None
        }
        Some(flag) if flag == "--smoke" => Some(PathBuf::from(
            args.next().ok_or("missing smoke frame output")?,
        )),
        _ => return Err("unknown argument".into()),
    };
    if args.next().is_some() {
        return Err("too many arguments".into());
    }
    if endurance_smoke {
        return solmarin_desktop::virtual_device::endurance_smoke(&runner).map_err(Into::into);
    }
    if presence_smoke {
        return solmarin_desktop::virtual_device::presence_smoke(&runner).map_err(Into::into);
    }
    if recovery_smoke {
        return solmarin_desktop::virtual_device::recovery_smoke(&runner).map_err(Into::into);
    }
    if desktop_smoke {
        let settings = tempfile::tempdir()?;
        return solmarin_desktop::virtual_device::desktop_smoke(&runner, settings.path())
            .map_err(Into::into);
    }
    if connection_smoke {
        return solmarin_desktop::virtual_device::connection_smoke(&runner).map_err(Into::into);
    }
    let sandbox = Sandbox::open(&runner)?;
    if let Some(output) = smoke_output {
        return smoke(sandbox, output).map_err(Into::into);
    }

    let mut context = solmarin_desktop::virtual_device::context();
    context.config_mut().app.windows.clear();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker = Arc::new(Mutex::new(None));
    let setup_worker = worker.clone();
    let run_cancel = cancel.clone();
    let app = tauri::Builder::default()
        .manage(State(Mutex::new(sandbox)))
        .invoke_handler(tauri::generate_handler![
            virtual_snapshot,
            virtual_input,
            virtual_connection,
            get_device_internals
        ])
        .setup(move |app| {
            use tauri::Manager;
            let handle = app.handle().clone();
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("virtual-device.html".into()),
            )
            .title("Solmarin — Simulated device / Simulated OS")
            .inner_size(520.0, 720.0)
            .min_inner_size(360.0, 420.0)
            .build()?;
            *setup_worker.lock().expect("worker lock") = Some(
                std::thread::Builder::new()
                    .name("virtual-device".into())
                    .spawn(move || {
                        while !run_cancel.load(Ordering::Relaxed) {
                            handle
                                .state::<State>()
                                .0
                                .lock()
                                .expect("sandbox lock")
                                .tick();
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    })?,
            );
            Ok(())
        })
        .build(context)?;
    app.run(|_, _| {});
    cancel.store(true, Ordering::Relaxed);
    if let Some(worker) = worker.lock().expect("worker lock").take() {
        let _ = worker.join();
    }
    Ok(())
}
