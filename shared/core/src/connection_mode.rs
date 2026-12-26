use std::sync::Mutex;

#[derive(Default)]
pub struct ConnectionSelection(Mutex<Selection>);

#[derive(Default)]
struct Selection {
    revision: u64,
    manual: bool,
}

#[derive(Clone, Copy)]
pub struct SelectionToken(u64);

impl ConnectionSelection {
    pub fn request(&self, manual: bool) -> Option<SelectionToken> {
        let mut selection = self.0.lock().unwrap();
        if !manual && selection.manual {
            return None;
        }
        selection.manual |= manual;
        selection.revision += 1;
        Some(SelectionToken(selection.revision))
    }

    pub fn is_current(&self, token: SelectionToken) -> bool {
        self.0.lock().unwrap().revision == token.0
    }

    pub fn apply_if_current(&self, token: SelectionToken, apply: impl FnOnce()) -> bool {
        let selection = self.0.lock().unwrap();
        if selection.revision != token.0 {
            return false;
        }
        // 应用结果期间阻止新的模式选择，避免旧扫描在切回局域网后重新覆盖状态。
        apply();
        drop(selection);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_to_lan_invalidates_pending_bluetooth_initialization() {
        let modes = ConnectionSelection::default();
        let bluetooth = modes.request(true).unwrap();
        let lan = modes.request(true).unwrap();
        assert!(!modes.is_current(bluetooth));
        assert!(modes.is_current(lan));
    }

    #[test]
    fn automatic_fallback_cannot_override_an_explicit_mode_choice() {
        let modes = ConnectionSelection::default();
        let automatic = modes.request(false).unwrap();
        let manual = modes.request(true).unwrap();
        assert!(!modes.is_current(automatic));
        assert!(modes.request(false).is_none());
        assert!(modes.is_current(manual));
    }

    #[test]
    fn only_the_last_of_rapid_mode_changes_can_apply() {
        let modes = ConnectionSelection::default();
        let first = modes.request(true).unwrap();
        let second = modes.request(true).unwrap();
        let third = modes.request(true).unwrap();
        assert!(!modes.is_current(first));
        assert!(!modes.is_current(second));
        assert!(modes.is_current(third));
        let mut applied = false;
        assert!(!modes.apply_if_current(first, || applied = true));
        assert!(!applied);
        assert!(modes.apply_if_current(third, || applied = true));
        assert!(applied);
    }
}
