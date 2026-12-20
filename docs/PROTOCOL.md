# FastTransfer 协议 v1

此协议由 `shared/core/src/protocol.rs` 实现，两端应复用共享 Rust 核心。局域网为 TCP，经典蓝牙为 RFCOMM 字节流；两者都在字节流上运行 TLS（ALPN `fasttransfer/1`），随后执行相同身份认证、确认、文件与校验流程。

## 发现

DNS-SD 服务类型 `_fasttransfer._tcp.local.`，主机名 `fasttransfer-<identity 前 16 个十六进制字符>.local.`。TXT 字段为 `version=1`、`id=<完整身份指纹>`、`name=<设备名>`、`platform=<系统平台>`；共享核心根据编译目标填入 `macOS` 或 `Windows`。TCP 端口由监听器选择，通过 SRV 公告。当前 LAN 监听和发现使用 IPv4；无可用非回环 IPv4 地址时判定 LAN 不可用。多网卡分别公告，发送依次尝试地址。接口变化每十秒检查；可互通性最终由连接结果判断。

蓝牙 SDP UUID 为 `7d2e4f10-6b91-4ec8-a739-c49218542301`，服务名 FastTransfer，ProtocolDescriptorList 包含 L2CAP UUID `0x0100` 和 RFCOMM UUID `0x0003` 及 channel ID（uint8）。channel ID 由服务发布返回值取得，不硬编码为发送目标。非持久服务，只在启用蓝牙及程序运行期间存在。Windows 端需要枚举此 UUID 对应的经典蓝牙服务并建立 RFCOMM Socket。

## 身份与认证

每台设备首次运行生成 Ed25519 密钥，身份 ID 为 `hex(SHA256(raw Ed25519 public key))`。独立自签名 TLS 证书和 PKCS#8 私钥也在首次运行生成并持久化。更换设备名称不会改变身份。信任以完整身份 ID 保存，不使用设备名、IP 或蓝牙地址。

TLS 证书验证器接受自签名证书并验证 TLS 握手签名；应用层在发送任何文件元数据前，将实际 TLS 证书与持久设备身份绑定，防止把自签名证书直接当作可信身份。TLS 1.2 / 1.3 由 rustls 支持；客户端不通过证书 CA 建立信任。

以下所有元数据帧使用 **4 字节网络序 uint32 长度 + UTF-8 JSON**，长度限制 16 KiB。二进制公钥、nonce、证书 hash 和签名均为小写 hex。签名的消息为以下数组的紧凑 JSON（serde_json 格式，UTF-8，不额外转义 Unicode，不附换行）。设备名称也纳入签名。

接收端先发送 Challenge：

```json
{"version":1,"nonce":"<32-byte random hex>","publicKey":"<32-byte Ed25519 public hex>","name":"设备名","certificateHash":"<SHA256 DER certificate hex>","signature":"<64-byte Ed25519 signature hex>"}
```

Challenge 签名消息：

```json
["fasttransfer/1/server",1,"<nonce>","<receiverPublicKey>","<receiverName>","<certificateHash>"]
```

发送端检查实际 TLS peer certificate 的 SHA256 与 certificateHash 一致，验签得到接收身份。LAN 目标身份必须与所选 mDNS 设备身份一致；蓝牙目标地址用于建立初次连接，不能充当自动信任身份。当前发送功能不持久化目标信任；自动接收信任只由接收端的已认证发送方身份决定。

发送端返回 Proof：

```json
{"publicKey":"<sender public hex>","name":"发送设备名","signature":"<signature hex>"}
```

Proof 签名消息：

```json
["fasttransfer/1/client","<nonce>","<receiverPublicKey>","<certificateHash>","<senderPublicKey>","<senderName>"]
```

接收方验签后计算发送方身份，决定是否已信任。新 nonce 防止重放；绑定接收方公钥与 TLS 证书防止跨证书转发认证。首次信任仍需要用户核对界面显示的指纹。

## 文件流程

1. 发送 Offer：`{"name":"file.zip","size":123,"sha256":"<file SHA256 hex>"}`。size 为 uint64。整个文件先在底层流式计算 SHA256。多个项目先形成一个 ZIP；空文件 size 为零。
2. 接收方检查文件名不含路径分隔符、控制字符等，向未信任设备请求用户确认，120 秒超时。返回 `{"accepted":true,"error":null}` 或 `{"accepted":false,"error":"原因"}`。拒绝则关闭连接。
3. 发送方发送恰好 size 个原始字节，不使用 JSON/Base64 包装。块缓冲 128 KiB；蓝牙原生桥接进一步按 RFCOMM MTU 分片，并通过异步完成回调施加发送背压。
4. 接收方写入目标目录内 `.fasttransfer-*.part` 临时文件，流式计算 SHA256。全部字节到达后 fsync，匹配 hash，再以不覆盖方式提交最终文件。同名文件添加 `(1)` 等序号。失败或取消时临时文件由 RAII 删除。
5. 提交成功后接收方发送 `{"accepted":true,"error":null}` 最终 ACK，发送方收到后才标记完成。若最终 ACK 丢失，接收方可能已经保存完整文件，发送方显示核对后再重发提示。

普通帧和数据 I/O 的空闲超时为 45 秒，TLS 握手为 30 秒；发送方等待接收确认的期限为 125 秒。接收方最终 ACK 和失败回包采用最多 2 秒的尽力写入，接收取消时直接关闭连接。校验完成后独立提交最终文件，提交前仍检查取消；最终重命名开始后以提交结果结束任务，避免已保存却标记取消。蓝牙建连及配对最长 90 秒，可取消。不做中途切换通道和断点续传。每个连接只处理一份 payload，完成后关闭。

## 生命周期与资源

Core 管理待发送队列、任务状态、设置与信任，不依赖 WebView。发现按需扫描 20 秒，之后停止 browse；mDNS 公告和接收监听保持。RFCOMM 仅在蓝牙模式打开后公告；八秒 inquiry 完成后才发起 SDP 查询。桥接收包缓冲上限 512 KiB，异常溢出关闭通道；出包只保留一个 MTU 的未完成写入。无 UI 时仍可接收来自已信任设备的文件。
