//! Looking at other programs, and stepping back for them.

use crate::platform::worker::{Message, post};
use std::ffi::c_void;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

/// Reports the end of a program with `Message::Ended`. Asks for the right to wait and no other, which
/// programs with protection against cheats grant to everybody.
pub struct Exit {
    process: HANDLE,
    wait: HANDLE,
}

unsafe extern "system" fn ended(pid: *mut c_void, _: bool) {
    post(Message::Ended(pid as usize as u32));
}

impl Exit {
    pub fn of(pid: u32) -> Option<Self> {
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok()?;
            let mut wait = HANDLE::default();
            let context = pid as usize as *const c_void;
            let r = RegisterWaitForSingleObject(
                &mut wait,
                process,
                Some(ended),
                Some(context),
                INFINITE,
                WT_EXECUTEONLYONCE,
            );
            if r.is_err() {
                let _ = CloseHandle(process);
                return None;
            }
            Some(Self { process, wait })
        }
    }
}

impl Drop for Exit {
    fn drop(&mut self) {
        unsafe {
            // Waits for a callback that is running, so the handle is not closed under it.
            let _ = UnregisterWaitEx(self.wait, Some(INVALID_HANDLE_VALUE));
            let _ = CloseHandle(self.process);
        }
    }
}

/// Leaves processor time, clock speed and memory to a game.
pub fn step_back(on: bool) {
    unsafe {
        let me = GetCurrentProcess();
        let _ = SetPriorityClass(me, if on { BELOW_NORMAL_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS });
        let mask = PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION;
        let power = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            // Without a mask Windows decides for itself again.
            ControlMask: if on { mask } else { 0 },
            StateMask: if on { mask } else { 0 },
        };
        let size = size_of_val(&power) as u32;
        let _ = SetProcessInformation(me, ProcessPowerThrottling, &power as *const _ as _, size);
        let memory = MEMORY_PRIORITY_INFORMATION {
            MemoryPriority: if on { MEMORY_PRIORITY_LOW } else { MEMORY_PRIORITY_NORMAL },
        };
        let size = size_of_val(&memory) as u32;
        let _ = SetProcessInformation(me, ProcessMemoryPriority, &memory as *const _ as _, size);
    }
}
