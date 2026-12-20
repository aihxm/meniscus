//! Keeps a graphics driver quiet while nothing is drawn.
//!
//! Radeon Anti-Lag measures every submission of a Direct3D 12 program in a thread of its own. It waits for
//! the next one with a ring of 256 fences. A fence of that ring which has never been used cannot be waited
//! for, so the driver polls with `Sleep(0)` until the program submits again. Games fill the ring within a
//! second. A program that draws a few frames and rests pays with a whole processor core.
//!
//! The cure is to fill the ring with tiny submissions. Afterwards the driver waits like everybody else.
//! Whether it polls is measured, so nothing is done where nothing is wrong.

use std::cell::Cell;
use std::time::Instant;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, GetProcessTimes, GetThreadTimes};
use windows::core::{Interface, Result};

const AMD: u32 = 0x1002;
const RING: usize = 256;
/// Length of a measurement, and the share of a core above which somebody is polling.
const LOOK_MS: u64 = 250;
const POLLING: f32 = 0.6;
/// Remedies in a row before the driver is left alone until the next occasion.
const PATIENCE: u32 = 3;

pub struct Warm {
    queue: ID3D12CommandQueue,
    list: ID3D12CommandList,
    _memory: ID3D12CommandAllocator,
    _heap: ID3D12QueryHeap,
    /// Start of the running measurement and the processor time at that moment.
    since: Cell<Option<(Instant, f32)>>,
    /// Remedies since the driver was last seen at rest.
    fills: Cell<u32>,
}

impl Warm {
    /// Nothing for other drivers.
    pub fn new(adapter: &wgpu::Adapter, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if adapter.get_info().vendor != AMD {
            return None;
        }
        let (device, queue) = unsafe {
            let d = device.as_hal::<wgpu::hal::api::Dx12>()?.raw_device().clone();
            let q = queue.as_hal::<wgpu::hal::api::Dx12>()?.as_raw().clone();
            (d, q)
        };
        let make = || -> Result<Self> {
            unsafe {
                let memory: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                let list: ID3D12GraphicsCommandList =
                    device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &memory, None)?;
                // Lists without any work are dropped before they reach the ring. A timestamp is the least
                // there is.
                let d = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 1, NodeMask: 0 };
                let mut heap: Option<ID3D12QueryHeap> = None;
                device.CreateQueryHeap(&d, &mut heap)?;
                let heap = heap.ok_or_else(windows::core::Error::empty)?;
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                list.Close()?;
                Ok(Self {
                    queue,
                    list: list.cast()?,
                    _memory: memory,
                    _heap: heap,
                    since: Cell::new(None),
                    fills: Cell::new(0),
                })
            }
        };
        make().map_err(|e| crate::utils::log::warn(format!("quiet driver: {}", e.message()))).ok()
    }

    /// One step of looking after the driver. Returns the milliseconds until the next step, or nothing when
    /// all is well.
    pub fn look(&self) -> Option<u64> {
        let Some((at, before)) = self.since.take() else {
            self.since.set(Some((Instant::now(), others_ms())));
            return Some(LOOK_MS);
        };
        let share = (others_ms() - before) / (at.elapsed().as_secs_f32() * 1000.0).max(1.0);
        if share < POLLING {
            self.fills.set(0);
            return None;
        }
        if self.fills.get() >= PATIENCE {
            crate::utils::log::warn("the graphics driver keeps polling");
            self.fills.set(0);
            return None;
        }
        self.fills.set(self.fills.get() + 1);
        let t = Instant::now();
        for _ in 0..RING {
            unsafe { self.queue.ExecuteCommandLists(&[Some(self.list.clone())]) };
        }
        crate::utils::log::info(format!(
            "the graphics driver polled ({:.0} % of a core), its ring was filled in {:.1} ms",
            share * 100.0,
            t.elapsed().as_secs_f32() * 1000.0
        ));
        Some(LOOK_MS)
    }
}

/// Processor time used so far by all threads but the calling one. The main thread draws, and a busy
/// animation is not a polling driver.
fn others_ms() -> f32 {
    let mut t = [[FILETIME::default(); 4]; 2];
    let ms = |t: FILETIME| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) as f64 / 10_000.0;
    unsafe {
        let [created, ended, kernel, user] = &mut t[0];
        let _ = GetProcessTimes(GetCurrentProcess(), created, ended, kernel, user);
        let [created, ended, kernel, user] = &mut t[1];
        let _ = GetThreadTimes(GetCurrentThread(), created, ended, kernel, user);
    }
    (ms(t[0][2]) + ms(t[0][3]) - ms(t[1][2]) - ms(t[1][3])) as f32
}
