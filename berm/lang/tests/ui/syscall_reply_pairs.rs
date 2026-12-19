berm_lang::syscalls! {
    namespace = "berm";
    mod kv {
        fn list(prefix: &str) -> &[(&str, &str)];
    }
}

fn main() {}
