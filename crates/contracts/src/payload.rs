//! 类型化载荷（change `retire-router-vml` design D1：自 `service-core`
//! 迁入 contracts —— typed 通路（VM 命令载荷，如 `ActionInvoke.args`）
//! 的零拷贝载体）。
//!
//! - 载荷 = `Typed(Arc<dyn Any + Send + Sync>)`：共享指针透传，零序列化。
//! - 序列化封装（JSON/bincode）**不是** `Payload` 的分支——它本身就是一个
//!   Message 类型（如 `Json(String)`），应用层自取所需。
//! - 旧 envelope 信封随总线退役（change `retire-router-vml` 5.1）；本类型只服务
//!   typed 通路。

use std::any::Any;
use std::fmt;
use std::sync::Arc;

/// 类型化载荷：通路只搬 `Arc`、不解释内容（载荷对承运方不透明）。
#[derive(Clone)]
pub enum Payload {
    /// 默认：共享 Message，零序列化透传。
    Typed(Arc<dyn Any + Send + Sync>),
}

impl Payload {
    pub fn new<T: Any + Send + Sync>(value: T) -> Self {
        Payload::Typed(Arc::new(value))
    }

    pub fn from_arc(arc: Arc<dyn Any + Send + Sync>) -> Self {
        Payload::Typed(arc)
    }

    /// downcast 候选：类型对不上返回 `None`（接收侧按类型不符拒收
    /// ——这是接收方契约 bug，不是路由错误）。
    pub fn downcast<T: Any + Send + Sync>(&self) -> Option<&T> {
        match self {
            Payload::Typed(arc) => arc.as_ref().downcast_ref::<T>(),
        }
    }
}

// 注: 不提供 `impl<T: Any + Send + Sync> From<T> for Payload` ——
// Payload 自身满足该 bound, 会与核心 blanket `impl<T> From<T> for T` 冲突
// (E0119)。取而代之用 `Payload::new(value)` 显式构造。

impl fmt::Debug for Payload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Payload::Typed")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct Pong(u64);

    #[test]
    fn payload_from_arc_and_debug() {
        let p = Payload::from_arc(Arc::new(Pong(5)));
        assert_eq!(p.downcast::<Pong>(), Some(&Pong(5)));
        assert_eq!(format!("{p:?}"), "Payload::Typed");
    }

    #[test]
    fn typed_payload_passes_without_serialization() {
        let p = Payload::new(Pong(42));
        let pong: &Pong = p.downcast().expect("Typed payload 直取");
        assert_eq!(*pong, Pong(42));
        // Arc 语义: 两次 downcast 指向同一值, 无拷贝
        let again: &Pong = p.downcast().unwrap();
        assert_eq!(again.0, 42);
        assert!(p.downcast::<u64>().is_none(), "类型对不上返回 None");
    }
}
