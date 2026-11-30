use berm_lang::{Result, tool};

/// Search the web
#[tool(prompt = "one", prompt = "two", prompt = "three", prompt = "four")]
fn search() -> Result<()> {
    Ok(())
}

fn main() {}
