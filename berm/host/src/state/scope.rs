use crate::state::commit::Entered;
use anyhow::Result;
use berm::{Changes, Scope};
use berm_api::host::Watch;
use std::{future::Future, pin::Pin};

impl Scope for Entered {
    fn complete(&mut self) -> Pin<Box<dyn Future<Output = Result<()>> + Send + '_>> {
        Box::pin(async move {
            if let Some(admitted) = &mut self.admitted {
                admitted.complete().await?;
            }
            if let Some(caller) = &self.caller {
                caller.complete().await?;
            }
            Ok(())
        })
    }

    fn own(&self) -> bool {
        true
    }

    fn close(
        self: Box<Self>,
        changes: Changes,
    ) -> Pin<Box<dyn Future<Output = Result<Changes>> + Send>> {
        Box::pin(async move {
            let Entered {
                commits,
                held,
                caller,
                admitted,
                first,
                service,
                whose,
            } = *self;
            let took = held.took().map(str::to_owned);
            let wrote = match &caller {
                Some(caller) => caller.wrote().await,
                None => false,
            };
            let watch = |whose| Watch {
                service: service.to_string(),
                whose,
            };
            let own = whose.filter(|_| wrote).map(|whose| watch(Some(whose)));
            let shared = held.wrote().await?.then(|| watch(None));
            let saved = commits.watches.of(own.into_iter().chain(shared));
            // Counted before the databases commit too, for a host that stops
            // between that and the count after.
            commits.watches.count(&saved).await?;
            if let Some(caller) = caller {
                caller.commit().await?;
            }
            held.commit().await?;
            if !saved.is_empty() {
                if let Err(error) = commits.watches.count(&saved).await {
                    tracing::error!(%error, "counting a save of watched data failed");
                }
                commits.watches.tell();
            }
            let changes = if first {
                commits.commit(Changes::default(), took).await?;
                changes
            } else {
                commits.commit(changes, took).await?;
                Changes::default()
            };
            match admitted {
                Some(admitted) => admitted.close(changes).await,
                None => Ok(changes),
            }
        })
    }
}
