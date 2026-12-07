# service-routing Specification

## Purpose

中心路由承载一切消息的收发语义：统一信封与类型化 payload、两级寻址（实例直呼与服务名直呼唯一实例）、请求/应答与 Router 持超时、fail-fast 零缓冲与死信观测，宿主/GUI/插件参与者一律对等。

## Requirements

### Requirement: Envelope and typed payload

Envelope 通路的一切通信 SHALL travel as an Envelope `{to, from, corr, kind,
payload}`. Payloads are typed by default (`Typed(Arc<dyn Any + Send + Sync>)`,
passed by pointer, no serialization); serialized forms SHALL be ordinary
message types, not Router branches. `from` SHALL carry only instance or actor
addresses; replies SHALL match `corr` in the pending table, never `from`.
`kind` SHALL NOT depend on `TypeId`. A failed downcast SHALL reject the
message into dead letters as `TypeMismatch`. actor 通路的消息不经 Envelope
(见 "Actor participation path"),其载荷传递 SHALL 同样零序列化、按指针。

#### Scenario: Typed payload passes by pointer

- **WHEN** a participant sends a Typed payload through the bus
- **THEN** the receiving participant obtains the same `Arc` without any
  serialization step

#### Scenario: Downcast mismatch is rejected and observed

- **WHEN** a receiver's expected message type does not match the delivered
  payload's concrete type
- **THEN** no handler runs, the message lands in dead letters, and the
  failure is recorded as `TypeMismatch`

### Requirement: Actor participation path

迁移域 SHALL 经 actor 参与通路收发消息:消息 **typed**(载荷按指针传递、
零序列化、错类型在编译期排除);信箱 **有界且 fail-fast** ——满即失败,
SHALL NOT 背压等待,SHALL NOT 隐式缓冲;**ask 由 future 直答且调用方持有
截止时限**,超时与失败 SHALL 以点名操作的错误回显给用户。一个域 SHALL
**整对迁移**(其服务侧与 view-model 侧同时改道),SHALL NOT 跨两条通路
分裂。actor 通路的保障 SHALL 与 Envelope 通路等价。

#### Scenario: A full actor mailbox fails immediately

- **WHEN** a bounded actor mailbox is full at delivery time
- **THEN** the send fails at once and the caller does not wait for any
  timeout or backpressure

#### Scenario: Ask timeout is owned by the caller and visible

- **WHEN** no reply arrives before the caller's deadline
- **THEN** the caller receives a timeout failure, the pending work is
  dropped, and the user sees the operation named as failed

#### Scenario: A domain migrates as a whole pair

- **WHEN** a domain moves to the actor path
- **THEN** both its service side and its view-model side move together, and
  no message of that domain travels the envelope path afterwards

#### Scenario: Failures remain observable

- **WHEN** an actor-path message cannot be delivered or its handling fails
- **THEN** the failure is recorded on the observability surface (logging
  and the bus-health view) just as envelope-path failures are

### Requirement: Instance and service-name addressing

Messages SHALL be addressable by instance (`Route::Instance(id)`) or by
service name (`Route::Service(name)`). The service-name form SHALL carry no
selection policy: the name SHALL resolve to the unique loaded instance of
that contract. Resolving a name whose service is not loaded or whose instance
is not `available` SHALL fail exactly as specified by the fail-fast delivery
requirement — there are no candidate instances to choose among and no hidden
buffering.

#### Scenario: Instance direct delivery

- **WHEN** a participant sends to `Route::Instance(id)` of a loaded instance
- **THEN** the envelope is delivered to that instance's mailbox

#### Scenario: Service name resolves to the unique instance

- **WHEN** a participant sends to `Route::Service(name)` for a loaded,
  `available` service
- **THEN** the envelope is delivered to that contract's single instance

#### Scenario: Service name with no loaded instance fails fast

- **WHEN** a participant sends to `Route::Service(name)` whose service has no
  loaded instance
- **THEN** delivery fails immediately with a routing error instead of
  selecting a candidate or holding the envelope

### Requirement: Request/reply with router-held timeouts

Envelope 通路的 ask SHALL put an envelope with `corr` on the bus and SHALL
complete via the reply envelope, which the Router matches to its pending
entry. The Router SHALL own the deadline **for envelope-path asks**: on
expiry it cancels the pending entry, records a dead letter, and the caller
receives `Err(Timeout)`. actor 通路的 ask 由 future 直答,**截止时限由调用方
持有**(见 "Actor participation path")。Runtime-driven participants receive
envelope-path ask results through an executor-agnostic future; host-driven
participants submit with `corr` and collect the reply at their mailbox.

#### Scenario: Question and answer both leave a trace

- **WHEN** a participant asks a service and the service replies
- **THEN** the reply is matched by `corr`, both envelopes are observable in
  the message trace, and the caller receives the typed reply

#### Scenario: Timeout is an observable event

- **WHEN** no reply arrives before the ask deadline
- **THEN** the Router cancels the pending entry, records a dead letter, and
  the caller receives `Err(Timeout)`

#### Scenario: Host-driven participant collects replies by polling

- **WHEN** the GUI submits an envelope-path ask with `corr` and the reply
  arrives
- **THEN** the reply lands in the GUI participant's mailbox and is observed
  on its next `poll()`

### Requirement: Fail-fast delivery with zero hidden buffering

When the target is not `available` (`loading`/`offline`/`error`), the Router
SHALL reject immediately: asks get `Err(TargetNotAvailable(state))`, tells
land in dead letters. A full per-outlet queue SHALL fail immediately
(`Err(DeadLetter(ChannelFull))` for asks, dead letter for tells), never
holding entries until timeouts. The Router SHALL NOT keep hidden queues for
unavailable or congested targets.

#### Scenario: Ask to a non-available target fails immediately

- **WHEN** a participant asks an instance in `error`
- **THEN** the ask returns `Err(TargetNotAvailable(error))` at once without
  waiting

#### Scenario: Tell to a non-available target dead-letters

- **WHEN** a participant tells an instance in `loading`
- **THEN** the envelope lands in dead letters immediately

#### Scenario: A full per-outlet queue fails immediately

- **WHEN** the target's per-outlet queue is full at delivery time
- **THEN** the delivery fails at once (asks get `Err(DeadLetter(ChannelFull))`)
  and the caller does not wait for the ask timeout

#### Scenario: GUI user operations report failures

- **WHEN** a user-triggered GUI operation is delivered to a service
- **THEN** it travels as an ask so any failure is returned to the user; tell
  is used only for fire-and-forget internal streams

### Requirement: Participant parity

每个参与者 SHALL 只属于一条通路。在 Envelope 通路内,全部参与者——宿主
actor、GUI、插件 actor——SHALL 以相同的信封经相同的 Router 通信,没有特权
参与者;actor 通路内各参与者同样对等。同一域的消息 SHALL NOT 分走两条通路。

#### Scenario: Plugin and host actors communicate identically

- **WHEN** a plugin actor and a host actor exchange messages
- **THEN** both use the same envelopes and Router paths with no special
  casing for either side

#### Scenario: One path per participant

- **WHEN** a domain migrates to the actor path
- **THEN** it stops sending and receiving envelope-path messages entirely;
  there is no dual-path delivery for the same fact

### Requirement: Mailbox polling for host-driven participants

Envelope 通路上,宿主参与者 (GUI) SHALL 以拉模式参与:它拥有 Route 与信箱
(Router 的 per-outlet 队列),经 `Listener` 的 `poll()`/`drain()`/`snapshot()`
在调用方线程同步取件。变更通知 SHALL 内带快照 `Arc`,`snapshot()` 无须回程;
按需查询用 corr ask。actor 通路上,界面 SHALL 经版本化快照与自有前台 watcher
取数(见 view-model-layer),SHALL NOT 收到任何回调。**中间层在任何通路上
SHALL NOT 暴露基于回调的 API**——唤醒以共享通道表达,由界面侧自查。

#### Scenario: GUI polls its mailbox on its own thread

- **WHEN** messages addressed to the GUI participant arrive on the envelope
  path
- **THEN** they land in its mailbox and are observed when the GUI next calls
  `poll()` on its own thread; no callback executes on runtime threads

#### Scenario: Snapshot needs no return trip

- **WHEN** a service publishes a data change to a GUI subscriber
- **THEN** the event carries the snapshot `Arc` and the subscriber's
  `snapshot()` returns that value without sending another message

#### Scenario: No callback on either path

- **WHEN** a message or a state change arrives for the GUI on either path
- **THEN** no middleware or domain callback executes on a runtime thread;
  the GUI observes it by polling its mailbox or by its watcher comparing
  snapshot versions

