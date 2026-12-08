//! Network / online-status monitor. The agent adapts: online tools and the cloud
//! advisor are only used while connectivity is confirmed.

use std::sync::atomic::{AtomicBool, Ordering};

static ONLINE: AtomicBool = AtomicBool::new(false);

pub(crate) fn online() -> bool {
    ONLINE.load(Ordering::Relaxed)
}

/// One connectivity probe against a domestic, highly-available endpoint.
pub(crate) fn check_now() -> bool {
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(5))
        .build();
    let ok = agent
        .head("https://www.baidu.com")
        .call()
        .map(|r| r.status() < 500)
        .unwrap_or(false);
    ONLINE.store(ok, Ordering::Relaxed);
    ok
}

pub(crate) fn spawn_monitor() {
    std::thread::spawn(|| loop {
        check_now();
        std::thread::sleep(std::time::Duration::from_secs(15));
    });
}
