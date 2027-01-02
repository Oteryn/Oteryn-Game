//! Windows counters. Run on a persistent worker, never on a render thread.
//! Process I/O includes sockets and devices. Only the disk counters represent
//! physical drives, and those include every process on the computer.
#[cfg(not(windows))]
pub(super) fn sample() -> serde_json::Value {
    serde_json::json!({"machine_unavailable":"unsupported_platform"})
}

#[cfg(windows)]
pub(super) fn sample() -> serde_json::Value {
    thread_local! {
        static PROBE: std::cell::RefCell<win::Probe> = std::cell::RefCell::new(win::Probe::default());
    }
    PROBE.with_borrow_mut(win::Probe::read)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod win {
    use serde_json::{Value, json};
    use std::{
        collections::HashMap,
        ptr::{null, null_mut},
        time::Instant,
    };
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{
                GetCurrentProcess, GetProcessIoCounters, GetProcessTimes, GetSystemTimes,
                IO_COUNTERS,
            },
        },
    };

    // MEMORYSTATUSEX and PDH_FMT_COUNTERVALUE_ITEM_W for PDH_FMT_DOUBLE.
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        length: u32,
        load: u32,
        total: u64,
        available: u64,
        rest: [u64; 5],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(memory: *mut Memory) -> i32;
    }
    type Handle = *mut std::ffi::c_void;
    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct Number {
        status: u32,
        value: f64,
    }
    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct Item {
        name: *const u16,
        number: Number,
    }
    const DOUBLE: u32 = 0x200;
    #[link(name = "pdh")]
    unsafe extern "system" {
        fn PdhOpenQueryW(source: *const u16, data: usize, query: *mut Handle) -> u32;
        fn PdhAddEnglishCounterW(
            query: Handle,
            path: *const u16,
            data: usize,
            counter: *mut Handle,
        ) -> u32;
        fn PdhCollectQueryData(query: Handle) -> u32;
        fn PdhCloseQuery(query: Handle) -> u32;
        fn PdhGetFormattedCounterValue(
            counter: Handle,
            fmt: u32,
            kind: *mut u32,
            value: *mut Number,
        ) -> u32;
        fn PdhGetFormattedCounterArrayW(
            counter: Handle,
            fmt: u32,
            size: *mut u32,
            count: *mut u32,
            items: *mut Item,
        ) -> u32;
    }
    const COUNTERS: [&str; 8] = [
        r"\PhysicalDisk(_Total)\Disk Read Bytes/sec",
        r"\PhysicalDisk(_Total)\Disk Write Bytes/sec",
        r"\PhysicalDisk(_Total)\Current Disk Queue Length",
        r"\PhysicalDisk(_Total)\Avg. Disk sec/Read",
        r"\PhysicalDisk(_Total)\Avg. Disk sec/Write",
        r"\GPU Engine(*)\Utilization Percentage",
        r"\GPU Process Memory(*)\Dedicated Usage",
        r"\GPU Adapter Memory(*)\Dedicated Usage",
    ];
    struct Query {
        handle: Handle,
        counters: [Handle; COUNTERS.len()],
    }
    impl Default for Query {
        fn default() -> Self {
            let mut query = Self {
                handle: null_mut(),
                counters: [null_mut(); COUNTERS.len()],
            };
            let mut h = null_mut();
            // SAFETY: all outputs are writable and paths live for each synchronous call.
            unsafe {
                if PdhOpenQueryW(null(), 0, &mut h) == 0 {
                    query.handle = h;
                    for (dst, name) in query.counters.iter_mut().zip(COUNTERS) {
                        let path: Vec<_> = name.encode_utf16().chain([0]).collect();
                        let mut counter = null_mut();
                        if PdhAddEnglishCounterW(h, path.as_ptr(), 0, &mut counter) == 0 {
                            *dst = counter
                        }
                    }
                }
            }
            query
        }
    }
    impl Drop for Query {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: we uniquely own this query and all of its counters.
                unsafe {
                    PdhCloseQuery(self.handle);
                }
            }
        }
    }
    impl Query {
        fn scalar(&self, index: usize) -> Option<f64> {
            let c = self.counters[index];
            let mut n = Number::default();
            // SAFETY: c belongs to the live query, n has the PDH double layout.
            (!c.is_null()
                && unsafe { PdhGetFormattedCounterValue(c, DOUBLE, null_mut(), &mut n) } == 0
                && n.status <= 1
                && n.value.is_finite())
            .then_some(n.value)
        }
        fn array(&self, index: usize, mut visit: impl FnMut(&str, f64)) {
            let c = self.counters[index];
            if c.is_null() {
                return;
            }
            let (mut bytes, mut count) = (0, 0);
            // SAFETY: the first call asks for bytes. Backing storage has the alignment
            // of Item, rounds up, and lives through decoding its UTF-16 suffix.
            unsafe {
                PdhGetFormattedCounterArrayW(c, DOUBLE, &mut bytes, &mut count, null_mut());
                if !(1..=16_777_216).contains(&bytes) {
                    return;
                }
                let mut buf = vec![Item::default(); (bytes as usize).div_ceil(size_of::<Item>())];
                if PdhGetFormattedCounterArrayW(c, DOUBLE, &mut bytes, &mut count, buf.as_mut_ptr())
                    != 0
                {
                    return;
                }
                let end = buf.as_ptr().addr() + size_of_val(buf.as_slice());
                for item in buf.iter().take(count as usize) {
                    let p = item.name.addr();
                    if item.number.status > 1
                        || !item.number.value.is_finite()
                        || p < buf.as_ptr().addr()
                        || p >= end
                        || !item.name.is_aligned()
                    {
                        continue;
                    }
                    let limit = (end - p) / 2;
                    if let Some(len) = (0..limit).find(|&i| *item.name.add(i) == 0) {
                        let words = std::slice::from_raw_parts(item.name, len);
                        visit(&String::from_utf16_lossy(words), item.number.value);
                    }
                }
            }
        }
        fn populate(&mut self, data: &mut Value) {
            // SAFETY: query handle stays valid until the worker exits.
            if self.handle.is_null() || unsafe { PdhCollectQueryData(self.handle) } != 0 {
                data["pdh_unavailable"] = Value::Bool(true);
                return;
            }
            for (i, key) in [
                "disk_read_bytes_per_s",
                "disk_write_bytes_per_s",
                "disk_queue",
                "disk_read_ms",
                "disk_write_ms",
            ]
            .into_iter()
            .enumerate()
            {
                data[key] =
                    json!(
                        self.scalar(i)
                            .map(|v| round(if i >= 3 { v * 1000. } else { v }))
                    );
            }
            let prefix = format!("pid_{}_", std::process::id());
            let mut host = HashMap::<String, f64>::new();
            let mut client = HashMap::<String, f64>::new();
            self.array(5, |name, pct| {
                if let Some((_, engine)) = name.split_once("_luid_") {
                    *host.entry(engine.to_owned()).or_default() += pct;
                    if name.starts_with(&prefix) {
                        *client.entry(engine.to_owned()).or_default() += pct;
                    }
                }
            });
            // Busiest engine across adapters. Concurrent engines are not additive.
            let busy = |m: HashMap<String, f64>| {
                m.into_values()
                    .reduce(f64::max)
                    .map(|v| round(v.clamp(0., 100.)))
            };
            data["gpu_host_pct"] = json!(busy(host));
            data["gpu_process_pct"] = json!(busy(client));
            for (i, key) in [
                (6, "gpu_process_dedicated_bytes"),
                (7, "gpu_host_dedicated_bytes"),
            ] {
                let mut total = None;
                self.array(i, |name, bytes| {
                    if (i == 6 && name.starts_with(&prefix))
                        || (i == 7 && name.starts_with("luid_"))
                    {
                        *total.get_or_insert(0_u64) += bytes as u64;
                    }
                });
                data[key] = json!(total);
            }
        }
    }
    fn round(v: f64) -> f64 {
        (v * 100.).round() / 100.
    }
    fn ticks(t: FILETIME) -> u64 {
        (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
    }
    #[derive(Default)]
    pub(super) struct Probe {
        query: Query,
        cpu: Option<(u64, u64, u64)>,
        io: Option<(Instant, [u64; 4])>,
    }
    impl Probe {
        pub(super) fn read(&mut self) -> Value {
            let mut data = json!({});
            self.query.populate(&mut data);
            // SAFETY: the pseudo-handle is ours. All output structures are sized,
            // initialized, and only consumed when their call succeeds.
            unsafe {
                let process = GetCurrentProcess();
                let mut ram = Memory {
                    length: size_of::<Memory>() as u32,
                    ..Default::default()
                };
                if GlobalMemoryStatusEx(&mut ram) != 0 {
                    data["ram_total_bytes"] = json!(ram.total);
                    data["ram_available_bytes"] = json!(ram.available);
                }
                let mut mem = PROCESS_MEMORY_COUNTERS_EX {
                    cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                    ..Default::default()
                };
                if K32GetProcessMemoryInfo(process, (&raw mut mem).cast(), mem.cb) != 0 {
                    data["ram_working_set_bytes"] = json!(mem.WorkingSetSize);
                    data["ram_private_bytes"] = json!(mem.PrivateUsage);
                    data["page_faults_total"] = json!(mem.PageFaultCount);
                }
                let [
                    mut idle,
                    mut kernel,
                    mut user,
                    mut born,
                    mut ended,
                    mut pk,
                    mut pu,
                ] = [FILETIME::default(); 7];
                if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0
                    && GetProcessTimes(process, &mut born, &mut ended, &mut pk, &mut pu) != 0
                {
                    let (total, idle, used) = (
                        ticks(kernel) + ticks(user),
                        ticks(idle),
                        ticks(pk) + ticks(pu),
                    );
                    let prev = self.cpu.replace((total, idle, used));
                    let delta = prev.filter(|(t, i, p)| total > *t && idle >= *i && used >= *p);
                    data["cpu_process_pct"] = json!(delta.map(|(t, _, p)| {
                        round(100. * (used - p) as f64 / (total - t) as f64).min(100.)
                    }));
                    data["cpu_host_pct"] = json!(delta.map(|(t, i, _)| {
                        round(100. * (1. - (idle - i) as f64 / (total - t) as f64)).max(0.)
                    }));
                }
                let mut io = IO_COUNTERS::default();
                if GetProcessIoCounters(process, &mut io) != 0 {
                    let now = Instant::now();
                    let counts = [
                        io.ReadTransferCount,
                        io.WriteTransferCount,
                        io.ReadOperationCount,
                        io.WriteOperationCount,
                    ];
                    let prev = self.io.replace((now, counts));
                    for (i, key) in [
                        "io_read_bytes",
                        "io_write_bytes",
                        "io_read_ops",
                        "io_write_ops",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        data[format!("{key}_total")] = json!(counts[i]);
                        data[format!("{key}_per_s")] =
                            json!(
                                prev.and_then(|(then, old)| counts[i].checked_sub(old[i]).map(
                                    |n| round(n as f64 / now.duration_since(then).as_secs_f64())
                                ))
                            );
                    }
                }
            }
            data
        }
    }
}
