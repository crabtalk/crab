//! Built service images and the libraries they link.
use berm_api::Manifest;
use berm_build::fixture;

fn manifest(package: &str) -> Manifest {
    Manifest::try_from(fixture::image(package).unwrap().as_slice()).unwrap()
}

#[test]
fn a_library_without_a_project_file_adds_nothing_to_the_manifest() {
    assert_eq!(manifest("crab-agent-relay").database_size, 64 << 20);
    let linked = manifest("berm-linked-services");
    assert!(linked.kits.is_empty());
    assert_eq!(
        linked
            .tools
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["inspect"]
    );
    assert_eq!(
        linked.deps.secrets,
        ["GITHUB_TOKEN", "UPSTASH_REDIS_REST_TOKEN"]
    );
    assert_eq!(
        linked.deps.http.fetch,
        ["api.github.com", "your-database.upstash.io"]
    );
    assert!(!linked.keeps_database());
    assert_eq!(linked.buffer, berm_api::DEFAULT_BUFFER);
    assert_eq!(linked.deps.unset(&[]), ["UPSTASH_REDIS_REST_TOKEN"]);
}

#[test]
fn first_party_tools_have_registered_catalog_jobs_in_the_built_image() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../services");
    let catalog = crabtalk_sdk::catalog::Catalog::listed();
    for group in ["agents", "web"] {
        for entry in std::fs::read_dir(root.join(group)).unwrap() {
            let dir = entry.unwrap().path();
            if !dir.join("crab.toml").is_file() {
                continue;
            }
            let image = std::fs::read(berm_build::build(&dir, None).unwrap()).unwrap();
            let manifest = Manifest::try_from(image.as_slice()).unwrap();
            for tool in manifest.tools.iter().filter(|tool| tool.public) {
                let job = tool.catalog.as_deref().unwrap_or_else(|| {
                    panic!("{}: {} has no catalog job", manifest.name, tool.name)
                });
                catalog.check(job).unwrap();
            }
        }
    }
}
