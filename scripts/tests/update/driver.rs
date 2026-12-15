impl App {
    pub(super) fn fixture(&mut self, ctx: &Context) {
        use std::fs;
        if !self.demo || !self.panel {
            return;
        }
        let root = std::path::PathBuf::from(std::env::var_os("SILAH_QA").unwrap());
        let mode = std::env::var("SILAH_CASE").unwrap();
        let now = self.since.elapsed().as_millis();
        let done = |s: &str| {
            fs::write(
                root.join("result"),
                format!("{} {s}", env!("CARGO_PKG_VERSION")),
            )
            .unwrap();
            platform::EXIT.store(true, Ordering::Release);
            ctx.send_viewport_cmd(ViewportCommand::Close);
        };
        let shot = |name: &str| {
            let file = root.join(format!("{name}.png"));
            if fs::File::create_new(root.join(name)).is_ok() {
                ctx.request_screenshot(move |im| {
                    image::save_buffer(
                        file,
                        im.as_raw(),
                        im.width() as u32,
                        im.height() as u32,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                });
            }
        };
        if now > 18000 {
            done("timeout");
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(12));
        if root.join("restarted").is_file() {
            if now > 4600 {
                done("healthy")
            }
            return;
        }
        if mode == "radiator" {
            if self.tab != 1 {
                self.tab = 1;
                self.data.fans.retain(|fan| fan.id != P28);
                for (i, id) in HEADERS.iter().enumerate() {
                    self.data.fans.push(Output {
                        id: id.to_string(),
                        name: format!("P28 {}", i + 1),
                        read_only: true,
                        rpm: Some(880),
                    });
                }
                self.data.header_rpm = [Some(774), Some(1083)];
                self.data.header_status = Some([1, 1]);
                self.fan = RAD.to_owned();
                self.cfg.state.radiator.mode = 1;
            }
            if now > 450 {
                shot("P28");
            }
            if now > 1250 {
                done("preview")
            }
            return;
        }
        self.tab = 4;
        if mode == "offline" && now > 1200 && matches!(self.updater.view.phase, Phase::Idle) {
            done("silent offline");
            return;
        }
        if mode == "current" && now > 800 && self.updater.view.phase == Phase::Current {
            done("current");
            return;
        }
        if let Some(msg) = &self.updater.error {
            if now > 400 {
                shot("error");
            }
            if root.join("error.png").is_file() && now > 1250 {
                done(msg)
            }
            return;
        }
        if self.updater.view.phase == Phase::Available && now > 350 {
            shot("available");
            if now < 880 {
                return;
            }
            if mode == "park" {
                if !root.join("parked").is_file() {
                    self.cfg.state.screen_brightness = 39;
                    fs::write(root.join("parked"), "").unwrap();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
                if self.cfg.state.screen_brightness != 39 {
                    done("lost draft");
                    return;
                }
            }
            self.begin_update();
            if mode == "success" {
                runtime::request(Request::Updater(UpdateAction::Install));
            }
        }
        let name = match self.updater.view.phase {
            Phase::Downloading(n, t) if t > 0 && n > t / 3 => "download",
            Phase::Verifying => "verify",
            Phase::Installing => "install",
            Phase::Restarting => "restart",
            _ => return,
        };
        shot(name);
    }
}
