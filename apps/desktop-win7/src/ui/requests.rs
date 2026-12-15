use crate::controller::{Request, RequestKind};

#[derive(Default)]
pub(super) struct Requests {
    pub generation: u64,
    pub(super) next_id: u64,
    pub open: Option<Request>,
    pub older: Option<Request>,
    pub send: Option<Request>,
    pub cancel: Option<Request>,
    pub(super) deferred_open: Option<String>,
    pub stream_id: Option<String>,
    pub disconnected: bool,
    pub approval_update: bool,
    pub approval_generation: u64,
    pub approval_mode: Option<String>,
}
impl Requests {
    pub fn can_navigate(&self) -> bool {
        !self.disconnected && self.send.is_none() && self.cancel.is_none()
    }
    pub fn allow_open(&mut self, id: &str) -> bool {
        if self.send.is_some() || self.cancel.is_some() {
            self.deferred_open = Some(id.to_owned());
            return false;
        }
        !self.disconnected
    }
    pub fn take_deferred_open(&mut self) -> Option<String> {
        if self.can_navigate() {
            self.deferred_open.take()
        } else {
            None
        }
    }
    pub fn begin(&mut self, kind: RequestKind) -> Request {
        self.next_id += 1;
        let request = Request {
            generation: self.generation,
            id: self.next_id,
            kind,
        };
        *self.slot(kind) = Some(request);
        request
    }
    fn slot(&mut self, kind: RequestKind) -> &mut Option<Request> {
        match kind {
            RequestKind::Open => &mut self.open,
            RequestKind::Older => &mut self.older,
            RequestKind::Send => &mut self.send,
            RequestKind::Cancel => &mut self.cancel,
        }
    }
    pub fn finish(&mut self, request: Request) -> bool {
        if self.disconnected || request.generation != self.generation {
            return false;
        }
        let slot = self.slot(request.kind);
        if *slot != Some(request) {
            return false;
        }
        *slot = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interaction_send_and_cancel_block_navigation_until_receipt() {
        for kind in [RequestKind::Send, RequestKind::Cancel] {
            let mut requests = Requests::default();
            let pending = requests.begin(kind);
            assert!(!requests.can_navigate());
            assert!(!requests.allow_open("a"));
            assert!(requests.take_deferred_open().is_none());
            assert_eq!(*requests.slot(kind), Some(pending));
            assert_eq!(requests.generation, pending.generation);
            assert!(requests.open.is_none(), "refresh must not start loading");
            assert!(requests.finish(pending));
            assert!(requests.can_navigate());
            assert_eq!(requests.take_deferred_open().as_deref(), Some("a"));
            assert!(requests.take_deferred_open().is_none());
            assert!(requests.allow_open("b"));
        }
    }
    #[test]
    fn interaction_switch_a_b_a_rejects_old_open_send_and_history_results() {
        for kind in [
            RequestKind::Open,
            RequestKind::Older,
            RequestKind::Send,
            RequestKind::Cancel,
        ] {
            let mut requests = Requests::default();
            let old = requests.begin(kind);
            requests.generation += 2;
            let current = requests.begin(kind);
            assert!(!requests.finish(old));
            assert!(requests.finish(current));
            assert!(!requests.finish(current));
        }
    }
}
