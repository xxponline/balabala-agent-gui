use probe_host::{run_all, test_plugin_path};

#[test]
fn s2_s5_end_to_end_through_shared_dylib() {
    let plugin = test_plugin_path();
    let summary = run_all(&plugin).expect("S2-S5 probe run");
    println!("{}", summary.render());
}
