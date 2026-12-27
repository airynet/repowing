use objc2::{
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
use std::{io, os::unix::process::CommandExt, process::Command};

pub(super) struct Activity(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl Drop for Activity {
    fn drop(&mut self) {
        // SAFETY: this token came from beginActivity and is ended exactly once.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}

pub(super) fn prepare(command: &mut Command) -> Activity {
    // Dispatch workers block SIGCHLD. If Git inherits that mask, GCM waits
    // forever for its own already-exited git config process. Change only the
    // child, including when GCM is launched directly for a browser login.
    // SAFETY: only async-signal-safe operations run in the child before exec.
    unsafe {
        let mut mask = 0;
        libc::sigemptyset(&mut mask);
        libc::sigaddset(&mut mask, libc::SIGCHLD);
        command.pre_exec(move || {
            if libc::sigprocmask(libc::SIG_UNBLOCK, &mask, std::ptr::null_mut()) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }

    // App Nap can delay polling for completion and cancellation when the
    // browser is frontmost. Keep normal idle display and system sleep enabled.
    Activity(
        NSProcessInfo::processInfo().beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
            &NSString::from_str("repowing Git operation"),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::super::{run_with_timeout, string, thread, Command, Duration};

    #[test]
    fn macos_helpers_receive_child_exit_signals_from_a_masked_worker() {
        const PROBE: &str = "REPOWING_TEST_CHILD_MASK";
        let blocked = || unsafe {
            let mut current = 0;
            assert_eq!(
                libc::pthread_sigmask(libc::SIG_BLOCK, std::ptr::null(), &mut current),
                0
            );
            libc::sigismember(&current, libc::SIGCHLD) == 1
        };
        if std::env::var_os(PROBE).is_some() {
            assert!(!blocked(), "the helper inherited the dispatch worker mask");
            println!("child mask verified");
            return;
        }
        let mut probe = Command::new(std::env::current_exe().unwrap());
        probe
            .env(PROBE, "1")
            .args(["--exact", thread::current().name().unwrap(), "--nocapture"]);
        // A disposable thread models the GPUI background executor.
        thread::spawn(move || {
            unsafe {
                let mut mask = 0;
                libc::sigemptyset(&mut mask);
                libc::sigaddset(&mut mask, libc::SIGCHLD);
                assert_eq!(
                    libc::pthread_sigmask(libc::SIG_BLOCK, &mask, std::ptr::null_mut()),
                    0
                );
            }
            assert!(blocked());
            let output =
                run_with_timeout(&mut probe, None, &|b| b.to_vec(), Duration::from_secs(5))
                    .unwrap();
            assert!(blocked(), "the worker mask changed");
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(string(&output).contains("child mask verified"));
        })
        .join()
        .unwrap();
    }
}
