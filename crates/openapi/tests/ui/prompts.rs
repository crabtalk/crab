extern crate alloc;
use berm_lang::http::Client;
const CLIENT: Client<'static> = Client {
    name: "Example",
    headers: &[],
};
crab_openapi::service! {
    spec: "../../../../crates/openapi/tests/specs/api.json", client: crate::CLIENT,
    operations: { #[doc = "Ping"] #[tool(prompt = "one", prompt = "two", prompt = "three", prompt = "four")] ping: "GET /ping" },
}
fn main() {}
