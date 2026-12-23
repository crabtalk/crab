use berm_lang::{Result, tool};

/// Open the inbox
#[tool(query, ui = "inbox")]
fn inbox() -> Result<()> {
    Ok(())
}

fn main() {}
