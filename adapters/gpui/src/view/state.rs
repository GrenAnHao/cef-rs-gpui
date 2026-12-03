use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ViewUxState {
    pub(crate) address: String,
    pub(crate) title: String,
    pub(crate) is_loading: bool,
    pub(crate) can_go_back: bool,
    pub(crate) can_go_forward: bool,
    pub(crate) main_http_status: Option<i32>,
    pub(crate) last_main_frame_error: Option<i32>,
    pub(crate) cursor: BrowserCursor,
    pub(crate) tooltip: String,
    pub(crate) status_text: String,
    pub(crate) favicon_urls: Vec<String>,
    pub(crate) fullscreen: bool,
    pub(crate) loading_progress_per_mille: u16,
    pub(crate) zoom_level_milli: i32,
    pub(crate) audio_muted: bool,
    pub(crate) draggable_regions: Vec<DraggableRegionRect>,
}

impl ViewUxState {
    pub(crate) fn apply_snapshot(&mut self, nav: &NavigationSnapshot) {
        self.address.clone_from(&nav.address);
        self.title.clone_from(&nav.title);
        self.is_loading = nav.is_loading;
        self.can_go_back = nav.can_go_back;
        self.can_go_forward = nav.can_go_forward;
        self.main_http_status = nav.main_http_status;
        self.last_main_frame_error = nav.last_main_frame_error;
        self.cursor = nav.cursor;
        self.tooltip = truncate_utf8_bytes(&nav.tooltip, MAX_TOOLTIP_BYTES);
        self.status_text = truncate_utf8_bytes(&nav.status_message, MAX_STATUS_MESSAGE_BYTES);
        self.favicon_urls = nav
            .favicon_urls
            .iter()
            .take(MAX_FAVICON_URLS)
            .map(|url| truncate_utf8_bytes(url, MAX_FAVICON_URL_BYTES))
            .collect();
        self.fullscreen = nav.fullscreen;
        self.loading_progress_per_mille = nav.loading_progress_per_mille.min(1000);
        self.zoom_level_milli = nav.zoom_level_milli;
        self.audio_muted = nav.audio_muted;
    }

    pub(crate) fn apply_event(
        &mut self,
        event: BrowserEvent,
    ) -> (Option<bool>, Option<ShortcutId>) {
        match event {
            BrowserEvent::CursorChanged(cursor) => self.cursor = cursor,
            BrowserEvent::TooltipChanged(text) => {
                self.tooltip = truncate_utf8_bytes(&text, MAX_TOOLTIP_BYTES);
            }
            BrowserEvent::StatusMessageChanged(text) => {
                self.status_text = truncate_utf8_bytes(&text, MAX_STATUS_MESSAGE_BYTES);
            }
            BrowserEvent::FaviconUrlsChanged(urls) => {
                self.favicon_urls = urls
                    .into_iter()
                    .take(MAX_FAVICON_URLS)
                    .map(|url| truncate_utf8_bytes(&url, MAX_FAVICON_URL_BYTES))
                    .collect();
            }
            BrowserEvent::FullscreenModeChanged(fullscreen) => self.fullscreen = fullscreen,
            BrowserEvent::LoadingProgressChanged(progress) => {
                self.loading_progress_per_mille = progress.min(1000);
            }
            BrowserEvent::ZoomLevelChanged(zoom_milli) => self.zoom_level_milli = zoom_milli,
            BrowserEvent::AudioMutedChanged(muted) => self.audio_muted = muted,
            BrowserEvent::FocusTaken { next } => return (Some(next), None),
            BrowserEvent::HostShortcutTriggered { id } => return (None, Some(id)),
            _ => {}
        }
        (None, None)
    }
}

pub(crate) fn clear_routing_and_filters(handle: &BrowserHandle) {
    handle.set_popup_ui_listener_active(false);
    handle.set_extended_event_mask(0);
    handle.set_popup_filter(None);
    handle.set_navigation_filter(None);
    handle.set_drag_enter_filter(None);
    handle.set_focus_filter(None);
    handle.set_pre_key_filter(None);
    handle.set_key_event_filter(None);
    handle.set_protocol_execution_filter(None);
    handle.set_browser_host_capabilities(None);
    handle.set_browser_resource_interceptor(None);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::view) struct PendingZoom {
    pub(in crate::view) target_milli: i32,
    pub(in crate::view) submitted_at: Instant,
}

pub(in crate::view) const ZOOM_IN_FLIGHT_TIMEOUT: Duration = Duration::from_millis(120);
pub(in crate::view) const ZOOM_EPSILON: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::view) enum ZoomFlushAction {
    Idle,
    UnlockedNoTail,
    Dispatch { level: f64, via_timeout: bool },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::view) struct ZoomGate {
    pub(in crate::view) desired_zoom_level: f64,
    pub(in crate::view) last_sent_zoom_level: f64,
    pub(in crate::view) zoom_in_flight: Option<(u64, Instant)>,
    pub(in crate::view) stats: ZoomGateStats,
}

impl ZoomGate {
    pub(in crate::view) fn desired_zoom_level(&self) -> f64 {
        self.desired_zoom_level
    }

    pub(in crate::view) fn stats(&self) -> ZoomGateStats {
        self.stats
    }

    pub(in crate::view) fn is_busy(&self) -> bool {
        self.zoom_in_flight.is_some()
            || (self.desired_zoom_level - self.last_sent_zoom_level).abs() > ZOOM_EPSILON
    }

    pub(in crate::view) fn has_deferred_tail(&self) -> bool {
        self.zoom_in_flight.is_some()
            && (self.desired_zoom_level - self.last_sent_zoom_level).abs() > ZOOM_EPSILON
    }

    pub(in crate::view) fn in_flight_since(&self) -> Option<Instant> {
        self.zoom_in_flight.map(|(_, sent_at)| sent_at)
    }

    pub(in crate::view) fn expire_if_ready(
        &mut self,
        current_frame_seq: u64,
        now: Instant,
    ) -> Option<bool> {
        let (sent_seq, sent_at) = self.zoom_in_flight?;
        if current_frame_seq > sent_seq {
            self.zoom_in_flight = None;
            Some(false)
        } else if now.saturating_duration_since(sent_at) > ZOOM_IN_FLIGHT_TIMEOUT {
            self.zoom_in_flight = None;
            Some(true)
        } else {
            None
        }
    }

    pub(in crate::view) fn plan_request(
        &mut self,
        target: f64,
        current_frame_seq: u64,
        now: Instant,
    ) -> Option<f64> {
        self.stats.requests = self.stats.requests.saturating_add(1);
        let _ = self.expire_if_ready(current_frame_seq, now);
        if self.zoom_in_flight.is_none() {
            if (target - self.last_sent_zoom_level).abs() > ZOOM_EPSILON {
                Some(target)
            } else {
                self.desired_zoom_level = target;
                None
            }
        } else {
            self.desired_zoom_level = target;
            self.stats.coalesced = self.stats.coalesced.saturating_add(1);
            None
        }
    }

    pub(in crate::view) fn poll_flush(
        &mut self,
        current_frame_seq: u64,
        now: Instant,
    ) -> ZoomFlushAction {
        let unlock = self.expire_if_ready(current_frame_seq, now);
        if self.zoom_in_flight.is_some() {
            return ZoomFlushAction::Idle;
        }
        if (self.desired_zoom_level - self.last_sent_zoom_level).abs() > ZOOM_EPSILON {
            ZoomFlushAction::Dispatch {
                level: self.desired_zoom_level,
                via_timeout: unlock == Some(true),
            }
        } else if unlock.is_some() {
            ZoomFlushAction::UnlockedNoTail
        } else {
            ZoomFlushAction::Idle
        }
    }

    pub(in crate::view) fn commit_sent(
        &mut self,
        sent_level: f64,
        current_frame_seq: u64,
        now: Instant,
        tail_flush_via_timeout: Option<bool>,
    ) {
        self.desired_zoom_level = sent_level;
        self.last_sent_zoom_level = sent_level;
        self.zoom_in_flight = Some((current_frame_seq, now));
        self.stats.dispatched = self.stats.dispatched.saturating_add(1);
        match tail_flush_via_timeout {
            Some(false) => {
                self.stats.frame_ack_flushes = self.stats.frame_ack_flushes.saturating_add(1);
            }
            Some(true) => {
                self.stats.timeout_flushes = self.stats.timeout_flushes.saturating_add(1);
            }
            None => {}
        }
    }

    pub(in crate::view) fn abort_deferred_tail(&mut self) {
        self.desired_zoom_level = self.last_sent_zoom_level;
        self.zoom_in_flight = None;
    }

    pub(in crate::view) fn clear_in_flight(&mut self) {
        self.zoom_in_flight = None;
    }

    pub(in crate::view) fn sync_external(&mut self, level: f64) {
        if level.is_finite() && !self.is_busy() {
            self.desired_zoom_level = level;
            self.last_sent_zoom_level = level;
        }
    }
}
