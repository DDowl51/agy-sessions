//! 生成组件清单与强引用，防止未显式调用的组件被链接器裁掉。

fn main() -> Result<(), String> {
    boot_build::generate()
}
