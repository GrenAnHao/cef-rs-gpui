use super::*;

impl EntityInputHandler for CefBrowser {
    fn accepts_text_input(&self, window: &mut Window, _cx: &mut Context<Self>) -> bool {
        self.text_context(window).is_ok()
    }

    fn text_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        _adjusted: &mut Option<std::ops::Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let Some(text) = &self.composition else {
            return Some(String::new());
        };
        let units: Vec<u16> = text.encode_utf16().collect();
        let start = range.start.min(units.len());
        let end = range.end.min(units.len()).max(start);
        Some(String::from_utf16_lossy(&units[start..end]))
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.composition_selection.clone(),
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        self.composition
            .as_ref()
            .map(|text| 0..text.encode_utf16().count())
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending_mark = self.input.borrow().pending_mark();
        if pending_mark {
            self.input.borrow_mut().note_overflow();
            self.clear_local_input();
            return;
        }
        if self.composition.is_none() {
            return;
        }
        if !self.accepts_text_input(window, cx) {
            self.reset_input(InputResetReason::FocusLost);
            return;
        }
        let _ = self.send_input_with_mirror(
            InputKind::ImeFinish {
                keep_selection: true,
            },
            false,
            Some(MirrorEffect::Clear),
            window,
        );
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.input
            .borrow_mut()
            .note_callback_entered(InputCallback::ReplaceText);
        let pending = self.input.borrow().pending();
        if !pending {
            if let Err(gate) = self.ensure_cef_focus(window) {
                self.input
                    .borrow_mut()
                    .note_callback_rejected(InputCallback::ReplaceText, gate);
                return;
            }
        }
        if let Err(gate) = self.text_context(window) {
            self.input
                .borrow_mut()
                .note_callback_rejected(InputCallback::ReplaceText, gate);
            self.reset_input(InputResetReason::FocusLost);
            return;
        }
        if text.encode_utf16().count() > MAX_INPUT_TEXT_UTF16 {
            self.reject_invalid_input();
            return;
        }
        let clear = self.composition.as_ref().map(|_| MirrorEffect::Clear);
        if let Some(range) = range {
            let Some(replacement) = bounded_replacement(range) else {
                self.reject_invalid_input();
                return;
            };
            // Preserve the caller's range: Windows CEF 146 cannot honor it,
            // so Runtime rejects this typed command rather than inserting
            // unscoped Text or claiming a document edit succeeded.
            let _ = self.send_input_with_mirror(
                InputKind::ReplaceText {
                    text: text.to_owned(),
                    replacement,
                },
                false,
                clear,
                window,
            );
        } else if text.is_empty() {
            let pending_mark = self.input.borrow().pending_mark();
            if pending_mark {
                self.input.borrow_mut().note_overflow();
                self.clear_local_input();
            } else if clear.is_some() {
                let _ = self.send_input_with_mirror(InputKind::ImeCancel, false, clear, window);
            }
        } else {
            let _ =
                self.send_input_with_mirror(InputKind::Text(text.to_owned()), false, clear, window);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        selection: Option<std::ops::Range<usize>>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.input
            .borrow_mut()
            .note_callback_entered(InputCallback::ReplaceAndMarkText);
        let pending = self.input.borrow().pending();
        if !pending {
            if let Err(gate) = self.ensure_cef_focus(window) {
                self.input
                    .borrow_mut()
                    .note_callback_rejected(InputCallback::ReplaceAndMarkText, gate);
                return;
            }
        }
        if let Err(gate) = self.text_context(window) {
            self.input
                .borrow_mut()
                .note_callback_rejected(InputCallback::ReplaceAndMarkText, gate);
            self.reset_input(InputResetReason::FocusLost);
            return;
        }
        if text.is_empty() {
            let pending_mark = self.input.borrow().pending_mark();
            if pending_mark {
                self.input.borrow_mut().note_overflow();
                self.clear_local_input();
            } else if self.composition.is_some() {
                let _ = self.send_input_with_mirror(
                    InputKind::ImeCancel,
                    false,
                    Some(MirrorEffect::Clear),
                    window,
                );
            }
            return;
        }
        let len = text.encode_utf16().count();
        let selected = selection.unwrap_or(len..len);
        let replacement = match range {
            Some(range) => match bounded_replacement(range) {
                Some(range) => Some(range),
                None => {
                    self.reject_invalid_input();
                    return;
                }
            },
            None => None,
        };
        if len > MAX_INPUT_TEXT_UTF16 || selected.start > selected.end || selected.end > len {
            self.reject_invalid_input();
            return;
        }
        // A Some replacement is forwarded unchanged for Runtime's typed
        // Windows rejection; never silently omit the requested range.
        let _ = self.send_input_with_mirror(
            InputKind::ImeSet {
                text: text.to_owned(),
                selection: Utf16Range {
                    start: selected.start as u32,
                    end: selected.end as u32,
                },
                replacement,
            },
            false,
            Some(MirrorEffect::Mark {
                text: text.to_owned(),
                selection: selected,
            }),
            window,
        );
    }

    fn bounds_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // Only the accepted composition selection is represented; this is not
        // a remote document layout API for arbitrary requested ranges.
        if range != self.composition_selection {
            return None;
        }
        let (_, _, geometry, _) = self.ime_geometry(window, element_bounds)?;
        Some(Bounds {
            origin: Point {
                x: px(geometry.x),
                y: px(geometry.y),
            },
            size: size(px(geometry.width), px(geometry.height)),
        })
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
