use super::{wide, Window, MESSAGES};
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowTextW;

impl Window {
    pub(super) fn render(&self) {
        let mut text = String::new();
        let lines = |text: &str| text.replace("\r\n", "\n").replace('\n', "\r\n");
        for message in &self.model.messages {
            let role = match message["role"].as_str().unwrap_or("") {
                "user" => "你 · 已开始",
                "assistant" => "助手",
                "system" => "系统",
                "developer" => "开发者",
                "tool" => "工具",
                _ => "消息",
            };
            text.push_str(&format!(
                "【{role}】\r\n{}\r\n\r\n",
                lines(message["content"].as_str().unwrap_or(""))
            ));
            append_attachments(&mut text, message);
        }
        if !self.streaming.is_empty() {
            text.push_str(&format!("【助手 · 生成中】\r\n{}", lines(&self.streaming)));
        }
        for item in &self.interactions.queue {
            text.push_str(&format!(
                "\r\n【排队等待 · {}】\r\n{}\r\n",
                item["position"],
                lines(item["content"].as_str().unwrap_or(""))
            ));
            append_attachments(&mut text, item);
        }
        if text.is_empty() {
            text = "欢迎使用 miniQ\r\n\r\n你的本地智能助手，让想法在这里开始。\r\n\r\n1. 点击右上角“模型设置”，连接本地或在线模型服务。\r\n2. 新建会话并选择项目目录，或从左侧选择已有会话。\r\n3. 在下方输入问题，或粘贴图片/文件，点击“发送”。\r\n\r\n提示：本地模型服务可不填写 API 密钥。".into();
        }
        unsafe {
            SetWindowTextW(self.control(MESSAGES), wide(&visible_text(&text)).as_ptr());
        }
    }
}
fn visible_text(text: &str) -> String {
    text.replace('\0', "\\0")
}

#[cfg(test)]
mod tests {
    #[test]
    fn transcript_nul_is_visible_without_losing_suffix() {
        assert_eq!(
            super::visible_text("正文\0后续\0附件"),
            "正文\\0后续\\0附件"
        );
    }
}
fn append_attachments(text: &mut String, message: &serde_json::Value) {
    for attachment in crate::attachments::from_message(message) {
        text.push_str(&format!(
            "附件：{}\r\n{}\r\n",
            attachment.name, attachment.path
        ));
    }
}
