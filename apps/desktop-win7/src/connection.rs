use miniq_local::ConnectionInfo;

/// The only local transport used by the Win7 host in the first stage.
#[derive(Clone, PartialEq, Eq)]
pub struct LocalDaemonEndpoint {
    pub port: u16,
    pub token: String,
}

impl std::fmt::Debug for LocalDaemonEndpoint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LocalDaemonEndpoint")
            .field("port", &self.port)
            .field("token", &"[REDACTED]")
            .finish()
    }
}

impl LocalDaemonEndpoint {
    pub fn from_connection(info: &ConnectionInfo) -> Self {
        Self {
            port: info.port,
            token: info.token.clone(),
        }
    }

    pub fn websocket_url(&self) -> String {
        format!(
            "ws://127.0.0.1:{}/ws?token={}",
            self.port,
            url_encode(&self.token)
        )
    }
}

fn url_encode(value: &str) -> String {
    value.bytes().fold(String::new(), |mut output, byte| {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            output.push(byte as char);
        } else {
            output.push('%');
            output.push_str(&format!("{byte:02X}"));
        }
        output
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniq_local::ConnectionInfo;

    #[test]
    fn endpoint_keeps_token_out_of_struct_debug() {
        let endpoint = LocalDaemonEndpoint {
            port: 4321,
            token: "a token/秘密".into(),
        };
        for debug in [format!("{endpoint:?}"), format!("{endpoint:#?}")] {
            assert!(debug.contains("LocalDaemonEndpoint"));
            assert!(debug.contains("4321"));
            assert!(debug.contains("[REDACTED]"));
            assert!(!debug.contains(&endpoint.token));
            assert!(!debug.contains(&url_encode(&endpoint.token)));
            assert!(!debug.contains("秘密"));
        }
    }

    #[test]
    fn websocket_url_encodes_token() {
        let endpoint = LocalDaemonEndpoint {
            port: 4321,
            token: "a token/秘密".into(),
        };
        assert_eq!(
            endpoint.websocket_url(),
            "ws://127.0.0.1:4321/ws?token=a%20token%2F%E7%A7%98%E5%AF%86"
        );
    }

    #[test]
    fn endpoint_reads_shared_daemon_record() {
        let info = ConnectionInfo::current(1234, "secret".into()).unwrap();
        let endpoint = LocalDaemonEndpoint::from_connection(&info);
        assert_eq!(endpoint.port, 1234);
        assert_eq!(endpoint.token, info.token);
        assert!(!format!("{endpoint:?}").contains(&info.token));
    }
}
