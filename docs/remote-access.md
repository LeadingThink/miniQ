# miniQ 多端与远程桌面

## 用户能力

- `移动问答`：手机浏览器直接请求在问 OneAPI；桌面离线也可使用。消息仅保存在该浏览器本地。
- `远程桌面`：手机展示桌面 daemon 中的项目、会话、实时生成、队列、计划、问题和审批，并可继续任务或取消任务。
- `离线推送`：手机 App 在后台时，任务完成、失败、需要审批/回答和桌面离线会通过 APNs / 极光推送提醒，内容端到端加密，支持免打扰时段；详见 [remote-push.md](remote-push.md)。
- 远程访问开启且已配置 API Key 时，daemon 会在 macOS 和 Linux 上尝试阻止空闲休眠。Linux 需要可用的 `systemd-inhibit` 和相应权限，Windows 暂不支持。屏幕仍可关闭，合盖或手动休眠后手机将无法连接。
- 桌面无需公网 IP 或端口映射。daemon 主动连接 relay，断线后指数退避重连；relay 短暂掉线时会保留手机连接 15 秒，给桌面恢复时间。

桌面端的本地聊天、文件、任务和审批由本机 daemon 提供，不依赖 relay。relay 只负责启用远程桌面时的加密转发；它不可用时，桌面本地功能仍可继续使用。

移动入口：`https://oneapi.zaiwenai.com/miniq/`

Android 与 iOS App 复用同一移动工作台。App 的 API Key 保存在系统安全存储（Android Keystore / iOS Keychain），网页端仍只保存到当前浏览器会话。

## 链路

```text
手机浏览器                         国内 relay                         桌面 miniQ
same API Key                                              same API Key (settings.json)
     |                                  |                           |
     |-- 派生 room/auth/AES key --------|-------- 同样派生 ----------|
     |                                  |<-- desktop 出站 WSS -------|
     |-- mobile WSS + room/auth ------->|                           |
     |== AES-256-GCM(JSON-RPC) =========|==========================>|
     |<================ 加密响应与事件 ==|===========================|
```

Key 通过带标签的 SHA-256 分别派生：

- 房间 ID：relay 用于路由；
- 认证 token：relay 只在内存中比对；
- AES-256 key：只存在于手机和桌面，用于端到端加密。

三个值相互独立，relay 不接收 API Key 原文，也不能解密 RPC、会话、工具参数或结果。房间在桌面在线时存在；桌面发生短暂网络抖动时，relay 会保留移动连接最多 15 秒，桌面恢复后继续使用原会话。超过宽限期仍未恢复时，移动连接才会关闭并进入正常重连流程；认证 token 不持久化。

同一个 API Key 对应同一个远程房间，房间内只允许一台桌面设备处于活动状态。同一台桌面因网络波动重连时会替换自己的旧连接，手机连接保持不变；另一台桌面使用相同 Key 接入时会收到冲突提示并在后台等待，不会抢占或干扰当前桌面。需要同时远程控制多台桌面时，应为每台桌面使用不同的 API Key。

## 安全边界

- 每房间最多 8 台移动设备，每连接每分钟最多 240 个加密帧，单帧上限 2 MiB。
- Relay 限制 Web Origin，30 秒心跳清理失活连接。
- daemon 拒绝远程执行 `settings.update`、`daemon.shutdown`、`workspace.open`、外部会话导入、MCP 配置修改和技能删除。
- daemon 记录最近 2,048 个来源/nonce，重复密文不会再次执行。
- 高风险本地工具仍遵循 miniQ 原有审批模式；远程端可处理已产生的审批。
- 网页端 API Key 只进入当前浏览器的 `sessionStorage`（用户主动勾选记住时才持久化）；原生 iOS/Android 端保存在系统安全存储中。设备 ID 才会进入网页端 `localStorage`，用于在重连时保持设备身份。

## 生产部署

- 节点：`119.29.21.235`
- Relay：systemd `miniq-relay.service`，监听 `127.0.0.1:9200`
- 公网 WSS：`wss://oneapi.zaiwenai.com/miniq-relay/ws`
- 健康检查：`https://oneapi.zaiwenai.com/miniq-relay/health`
- 移动静态站：Caddy `handle_path /miniq/*`

桌面端「设置 → 服务与远程 → 允许远程连接」默认开启。新配置和未保存过该开关的旧配置会在有 API Key 时自动连接 relay，无 Key 时等待配置。已保存的关闭状态会保留。如需停用，关闭开关并点击「保存并返回」。
