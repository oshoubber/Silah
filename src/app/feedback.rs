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
        self.progress = None;
        self.sending = false;
    }

    pub fn expect_display(&mut self) {
        self.sending = true;
        self.flash("Sending to display…");
    }

    pub fn notice(&mut self, msg: String) {
        if msg == "@display-ready" {
            // Normal playback at startup should neither announce itself nor
            // replace a more useful message from another part of the app.
            self.progress = None;
            if std::mem::take(&mut self.sending) {
                self.flash("Display updated");
            }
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
        status.notice("@display-progress:Preparing video   50%".into());
        assert_eq!(status.text(&ctx, Instant::now()), "Preparing video   50%");
        status.notice("@display-ready".into());
        assert_eq!(status.text(&ctx, Instant::now()), "Display updated");
        let later = Instant::now() + Duration::from_secs(6);
        assert_eq!(status.text(&ctx, later), "");
        status.notice("Write failed".into());
        status.notice("@display-ready".into());
        assert_eq!(status.text(&ctx, later), "Write failed");
    }
}
