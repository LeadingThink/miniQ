//! Official public conversation links and their relay endpoint.
pub const SHARE_API: &str = "https://oneapi.zaiwenai.com/miniq-relay/shares";
pub const SHARE_VIEW: &str = "https://oneapi.zaiwenai.com/miniq/?share=";

pub fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
