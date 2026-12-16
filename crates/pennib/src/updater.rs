//! Update notice and installer (desktop). The work is done by `pennib_web::update`; this file is the UI glue:
//! a quiet check at startup, a status-bar notice, the "Update now" dialog and the restart.
use super::*;
use pennib_web::update as up;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set by "Restart now"; the quit hook then starts the updated build after this process has closed.
pub(crate) static RESTART: AtomicBool = AtomicBool::new(false);

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }

impl Pennib {
    /// At startup: clear what an earlier update left behind, then look for a newer release (at most every 12 hours).
    pub(crate) fn update_startup(&mut self, cx: &mut Context<Self>) {
        cx.background_spawn(async { up::cleanup_leftovers(); }).detach();
        if !self.update_check || std::env::var_os("PENNIB_NO_UPDATE_CHECK").is_some() { return; }
        if now().saturating_sub(self.update_last) < up::CHECK_EVERY_SECS { return; }
        self.update_check_job(false, cx);
    }

    /// Ask GitHub for the latest release off the UI thread. `manual`: show the answer in a dialog even when there is none.
    pub(crate) fn update_check_job(&mut self, manual: bool, cx: &mut Context<Self>) {
        if manual {
            if matches!(self.dialog, Some(Dialog::Busy(..))) { return; }
            self.dialog = Some(Dialog::Busy("Check for updates".into(), "Asking github.com for the latest release...".into()));
        }
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async { up::check() }).await;
            this.update(cx, |t, cx| {
                t.update_last = now();
                t.save_settings();
                let busy = matches!(t.dialog, Some(Dialog::Busy(..)));
                match r {
                    Ok(Some(rel)) if manual || rel.version != t.update_skip => {
                        t.upd = Some(rel.clone());
                        if manual || !busy && t.dialog.is_none() { t.dialog = Some(Dialog::Update(rel)); }
                    }
                    Ok(_) => if manual { t.dialog = Some(Dialog::Msg("Check for updates".into(), format!("{} {} is up to date.", branding::APP_NAME, up::current()))); },
                    Err(e) => if manual { t.dialog = Some(Dialog::Msg("Check for updates".into(), format!("Could not check for a new version.\n{e}"))); },
                }
                cx.notify();
            }).ok();
        }).detach();
    }

    /// Download, verify and install `rel` off the UI thread; then offer a restart.
    pub(crate) fn update_install_job(&mut self, rel: up::Release, cx: &mut Context<Self>) {
        if matches!(self.dialog, Some(Dialog::Busy(..))) { return; }
        self.dialog = Some(Dialog::Busy("Update".into(), format!("Downloading {} from github.com and checking it...\nThis can take a minute.", rel.version)));
        cx.spawn(async move |this, cx| {
            let job = rel.clone();
            let r = cx.background_spawn(async move {
                let st = up::download(&job, &|_| {})?;
                up::apply(&st)
            }).await;
            this.update(cx, |t, cx| {
                match r {
                    Ok(()) => { t.upd = None; t.dialog = Some(Dialog::Restart(rel.version.clone())); }
                    Err(e) => t.dialog = Some(Dialog::Msg("Update failed".into(), format!("{e}\n\nNothing was changed. You can download {} yourself:\n{}", rel.version, rel.page))),
                }
                cx.notify();
            }).ok();
        }).detach();
    }

    pub(crate) fn update_skip_version(&mut self, version: &str, cx: &mut Context<Self>) {
        self.update_skip = version.to_string();
        self.upd = None;
        self.dialog = None;
        self.save_settings();
        cx.notify();
    }

    /// Quit (asking about unsaved tabs first) and start the new build when the process has closed.
    pub(crate) fn update_restart(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        RESTART.store(true, Ordering::SeqCst);
        if self.should_close(cx) { cx.quit(); }
        cx.notify();
    }

    pub(crate) fn update_auto_toggle(&mut self, cx: &mut Context<Self>) {
        self.update_check = !self.update_check;
        self.save_settings();
        cx.notify();
    }
}
