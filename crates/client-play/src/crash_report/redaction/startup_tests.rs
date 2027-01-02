use super::{PLACEHOLDER, redact};

#[test]
fn ordinary_startup_records_stay_readable() {
    let records = [
        r#"2026-12-27T10:00:00.000001Z  INFO main ThreadId(01) oteryn_client::bevy_shell::diagnostics: Oteryn client starting build="dev" os="windows" arch="x86_64" filter="Options""#,
        r#"2026-12-27T10:00:00.100000Z  INFO main ThreadId(01) bevy_render::renderer: AdapterInfo { name: "AMD Radeon RX 7800 XT", vendor: 4098, device: 29822, device_type: DiscreteGpu, device_pci_bus_id: "0000:03:00.0", driver: "AMD proprietary driver", driver_info: "26.6.1", backend: Vulkan, subgroup_min_size: 32, subgroup_max_size: 64, transient_saves_memory: Some(false), limit_bucket: None }"#,
        r#"INFO bevy_diagnostic::system_information_diagnostics_plugin::internal: SystemInfo { os: "Windows 11 Pro", kernel: "26100", cpu: "AMD Ryzen 7", core_count: "8", memory: "31.9 GiB" }"#,
        "INFO bevy_winit::system: Creating new window Oteryn (0v0)",
        "oteryn-client ts=1798365600000 level=info module=platform event=platform_call_end outcome=ok ms=257 endpoint=directory attempts=1 status=200",
        "oteryn-client ts=1 level=warn module=admission event=admission_refused stage=admit server_code=1105",
        "level=warn module=node event=boot_failed code=E1051 name=JOIN_UNAVAILABLE cat=TIMEOUT session_gen=7",
        r"WARN oteryn_client::bevy_shell::diagnostics: The client crashed last time; log saved at C:\Users\Ari\AppData\Roaming\Oteryn\crashes\crash-2026-12-27T09-54-56.789Z.log",
        r#"WARN bevy_asset::server: Path not found: "C:\\Program Files (x86)\\Oteryn\\assets\\ui\\panel.png""#,
        r"INFO oteryn_client: data root \\?\D:\Games\Oteryn",
        r"panicked at apps\client\src\features\0006-world-spatial-entities\view.rs:12:5",
        "WARN wgpu_hal::vulkan::instance: GENERAL [Loader Message (0x0)]\n\tlayer manifest C:\\ProgramData\\obs-hook\\obs-vulkan64.dat",
        "ERROR wgpu_core::device: In a render pass, attachment sizes differ",
        "ERROR bevy_core_pipeline::core_2d::main_opaque_pass_2d_node: Error encountered while rendering the 2d opaque phase",
        "WARN winit::platform_impl::windows::keyboard: The event_info was None when it was expected to be some",
        "WARN winit::platform_impl::windows::event_loop: Failed to MsgWaitForMultipleObjectsEx: error code 5",
        "WARN wgpu_hal::gles::fence: Tried to wait for 3 but that value has not been signalled yet",
        "ERROR wgpu_hal::dx12: Root signature serialization error",
        "WARN bevy_render::renderer: This is likely to be very slow. See https://bevy.org/learn/errors/b0006/",
        "ERROR wgpu::backend::wgpu_core: Please report it to https://github.com/gfx-rs/wgpu",
        "WARN bevy_image: failed to decode image footprint, unsigned format",
        "INFO oteryn_client::bevy_shell::game_ui::hotkeys: loaded 12 hotkeys",
        "DEBUG oteryn_client::play::session_loop: state=waiting_for_first_snapshot",
    ];
    let hidden: Vec<_> = records
        .into_iter()
        .filter(|record| redact(record) != *record)
        .collect();
    assert!(hidden.is_empty(), "wrongly hidden: {hidden:#?}");
}

#[test]
fn credentials_stay_hidden_in_every_shape() {
    let records = [
        // Bearer tokens and authorization headers.
        "Authorization: Bearer abc.def.ghi",
        "aUtHoRiZaTiOn:\r\n bEaReR\r\n abc",
        "Basic\tdXNlcjpwdw==",
        "Basic\ndXNlcjpwdw==",
        "Autho\nrization: Digest abc",
        "acc\ness_to\nken=abc",
        // OAuth code, state and verifier.
        "code=4/0AbCdEf",
        "code=E1051x",
        "?code=E1051",
        "CoDe\n=\nabc",
        "error code abc123",
        "state=Zm9vYmFyMTIzNDU2Nzg5",
        "\"STATE\":\n\"Zm9vYmFyMTIzNDU2Nzg5\"",
        "GET /callback?state=xyz",
        "x=1&state=xyz",
        "verifier=abc",
        "%76erifier=abc",
        // Tickets and device credentials.
        "TICKET abc",
        "game_login_ticket=abc",
        "device_credential: abc",
        "device_key=abc",
        "%74icket=abc",
        // Passwords.
        "PassWord=hunter2",
        "pass\nword=hunter2",
        "pass=hunter2",
        "render pass: hunter2",
        "render pass = hunter2",
        "render pass\nword=hunter2",
        "pass%77ord=hunter2",
        "keyboard event KeyEvent { logical_key: Character(\"h\") }",
        // Cookies and session values.
        "Set-Cookie: a=b",
        "cOoKiE:\n a=b",
        "session_gen=abc",
        "session=7",
        // Private keys.
        "-----BEGIN PRIVATE KEY-----\nMIIabc\n-----END PRIVATE KEY-----",
        "-----BEGIN PRI\nVATE KE\nY-----",
        // E-mail addresses and URLs.
        "ari@example.test",
        "ari%40example.test",
        "https://example.test/a?b=c",
        "https://ari:pw@example.test/",
        "https://bevy.org/learn/errors/b0006?a=b",
        "https://bevy.org/learn/errors/b0006?abc",
        "https://ari:pw@bevy.org/learn/errors/b0006",
        "https://github.com/gfx-rs/wgpu@example.test",
        "https://github.com/gfx-rs/wgpu https://example.test/",
        // Ordinary text beside a credential, and escapes inside a path.
        r"C:\Users\Ari\token.txt",
        r"C:\Users\Ari ticket=abc",
        r"C:\Users\\u0070ass",
        r"C:\Users\x70ass",
        r"C:\Users: \Z",
        r"apps\client\src\u{70}ass.rs",
        "loaded 12 hotkeys key=abc",
        "hotkeys-key",
    ];
    let visible: Vec<_> = records
        .into_iter()
        .filter(|record| redact(record) != PLACEHOLDER)
        .collect();
    assert!(visible.is_empty(), "wrongly visible: {visible:#?}");
}
