//! A saved pair of images of every ABI version a host runs, from
//! `MIN_ABI_VERSION` to `ABI_VERSION`: each keeps loading and running, only
//! the current version is deployed, and a rollback deploys any of them.

use anyhow::{Context, Result};
use berm_abi::{ABI_VERSION, MIN_ABI_VERSION};
use berm_api::{Manifest, UnspokenAbi};
use berm_build::fixture::{COMPAT, Compat};
use berm_host::test::TestHost;

#[test]
fn every_saved_pair_is_of_a_version_a_host_runs() {
    for pair in COMPAT {
        assert!(
            (MIN_ABI_VERSION..=ABI_VERSION).contains(&pair.version),
            "ABI version {} is retired; delete its row",
            pair.version
        );
    }
}

#[tokio::test]
async fn every_abi_version_keeps_running_and_only_the_current_deploys_but_any_rolls_back()
-> Result<()> {
    for version in MIN_ABI_VERSION..=ABI_VERSION {
        let pair = COMPAT
            .iter()
            .find(|pair| pair.version == version)
            .with_context(|| {
                format!("no saved pair of ABI version {version}; add its row to COMPAT")
            })?;
        for (service, sha256) in pair.images() {
            let image = Compat::image(sha256)?;
            let deployed = Manifest::try_from(image.as_slice());
            if version == ABI_VERSION {
                deployed.with_context(|| format!("{service} of ABI version {version}"))?;
            } else {
                let refused = deployed.expect_err("a deploy accepts only ABI_VERSION");
                assert!(
                    refused.is::<UnspokenAbi>(),
                    "{service} of ABI version {version}: {refused:#}"
                );
            }
            let manifest = Manifest::retained(&image)
                .with_context(|| format!("{service} of ABI version {version} as a rollback"))?;
            assert_eq!(manifest.abi_version, Some(version), "{service}");
            TestHost::open(0)
                .await?
                .rolled_back(service, &image)
                .await
                .with_context(|| format!("{service} of ABI version {version} rolled back"))?;
            let host = TestHost::open(0).await?;
            host.restored(service, &image).await?;
            let loaded = host
                .host
                .get(service)
                .with_context(|| format!("{service} of ABI version {version} did not load"))?;
            let mut tools: Vec<_> = loaded.tools().collect();
            tools.sort_unstable();
            let declared: Vec<_> = manifest
                .tools
                .iter()
                .map(|tool| tool.name.as_str())
                .collect();
            assert_eq!(tools, declared, "{service} of ABI version {version}");
            for tool in declared {
                host.call(service, tool, b"{}")
                    .await
                    .with_context(|| format!("{service}.{tool} of ABI version {version}"))?;
            }
        }
    }
    Ok(())
}
