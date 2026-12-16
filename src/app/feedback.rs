use super::*;

#[derive(Default)]
pub(super) struct Status {
    message: String,
    expires: Option<Instant>,
    progress: Option<String>,
    sending: bool,
}

impl Status {
    pub fn new(message: String) -> Self {
        let mut status = Self::default();
        if message != "Imported original settings" {
            status.message = message;
        }
        status
    }

    pub fn flash(&mut self, message: impl Into<String>) {
        self.message = message.into();
        self.expires = Some(Instant::now() + Duration::from_secs(4));
    }

    pub fn error(&mut self, message: impl Into<String>) {
        self.message = message.into();
        self.expires = None;
    }

    pub fn sending(&self) -> bool {
        self.sending
    }

    pub fn expect_display(&mut self) {
        self.sending = true;
        self.progress = None;
        self.flash("Sending to display…");
    }

    pub fn notice(&mut self, msg: String) {
        if msg == "@display-ready" {
            // Normal playback at startup should neither announce itself nor
            // replace a more useful message from another part of the app.
            self.progress = None;
            if std::mem::take(&mut self.sending) && self.expires.is_some() {
                self.flash("Display updated");
            }
        } else if let Some(retry) = msg.strip_prefix("@display-retry:") {
            self.sending = false;
            self.progress = Some(retry.into());
        } else if let Some(error) = msg.strip_prefix("@display-error:") {
            self.sending = false;
            self.progress = None;
            self.error(error);
        } else if let Some(progress) = msg.strip_prefix("@display-progress:") {
            self.progress = Some(progress.into());
        } else if matches!(
            msg.as_str(),
            "Identifying for five seconds" | "L-Connect service updated"
        ) {
            self.flash(msg);
        } else {
            self.error(msg);
        }
    }

    pub fn text(&self, ctx: &Context, now: Instant) -> &str {
        if let Some(progress) = &self.progress {
            return progress;
        }
        if let Some(end) = self.expires {
            if now >= end {
                return "";
            }
            ctx.request_repaint_after(end - now);
        }
        &self.message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_is_quiet_and_only_confirmations_expire() {
        let ctx = Context::default();
        let mut status = Status::default();
        status.notice("@display-ready".into());
        assert_eq!(status.text(&ctx, Instant::now()), "");
        status.flash("Saved Quiet");
        status.notice("@display-ready".into());
        assert_eq!(status.text(&ctx, Instant::now()), "Saved Quiet");
        status.expect_display();
        assert!(status.sending());
        status.notice("@display-progress:Preparing video   50%".into());
        assert!(status.sending());
        assert_eq!(status.text(&ctx, Instant::now()), "Preparing video   50%");
        status.notice("@display-ready".into());
        assert!(!status.sending());
        assert_eq!(status.text(&ctx, Instant::now()), "Display updated");
        let later = Instant::now() + Duration::from_secs(6);
        assert_eq!(status.text(&ctx, later), "");
        status.notice("Write failed".into());
        status.notice("@display-ready".into());
        assert_eq!(status.text(&ctx, later), "Write failed");
    }

    #[test]
    fn recovery_does_not_block_manual_sends_or_erase_other_errors() {
        let ctx = Context::default();
        let mut status = Status::default();
        status.expect_display();
        status.notice("@display-retry:OLED reconnecting in 5s".into());
        assert!(!status.sending());
        assert_eq!(status.text(&ctx, Instant::now()), "OLED reconnecting in 5s");
        status.notice("Fan unavailable".into());
        status.notice("@display-ready".into());
        assert_eq!(status.text(&ctx, Instant::now()), "Fan unavailable");
    }

    #[test]
    fn only_display_results_end_a_send() {
        let ctx = Context::default();
        let mut status = Status::default();
        status.expect_display();
        status.notice("Fan unavailable".into());
        assert!(status.sending());
        status.notice("@display-ready".into());
        assert!(!status.sending());
        assert_eq!(status.text(&ctx, Instant::now()), "Fan unavailable");
        status.expect_display();
        status.notice("@display-progress:Reconnecting…".into());
        assert!(status.sending());
        status.notice("@display-error:No OLED".into());
        assert!(!status.sending());
        assert_eq!(status.text(&ctx, Instant::now()), "No OLED");
    }
}
