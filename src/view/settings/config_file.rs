//! service-config change task 1.1/1.2: workspace 下每服务一文件的配置帮助。
//!
//! change `cpp-language-subsystem` design D11: 实现已抽取到共享 crate
//! [`app_core::config`]（服务 crate 无法依赖 binary），本模块保留原路径作
//! re-export — 既有 `crate::view::settings::config_file::*` 引用与测试不破。
//!
//! 单一写者纪律见 [`app_core::config`] 模块文档。

#![allow(unused_imports)] // re-export 只被测试构建消费 (生产首个消费者在服务侧)
pub use app_core::config::{CONFIG_VERSION, load, path, save};
