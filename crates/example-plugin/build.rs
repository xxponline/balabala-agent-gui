//! 示例插件构建脚本：打印 cargo 协议指令 + 嵌入契约构建指纹与契约名导出符号
//! （task 3.2 / design D8、D12 路线甲；change singleton-per-contract design D2；
//! 指令位置见 change restore-print-lint-gate design D3 —— print 守门只豁免
//! build-script 单元里的 `cargo:` 字面量，故 `service_plugin::build` 不再代打）。
fn main() {
    if let Some(src) = service_plugin::build::contract_source() {
        println!("cargo:rerun-if-changed={}", src.display());
    }
    service_plugin::build::emit_fingerprint();
    service_plugin::build::emit_contract_name("demo");
}
