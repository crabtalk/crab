use alloc::string::String;
use berm_lang::{Caller, Result, abi::secrets::Id, caller, caller_storage, deny, random, secret};

const CLAIM_ACCOUNT: &str = "claim_account";

pub(crate) struct Account {
    pub member: String,
    pub claim_id: Option<String>,
}

impl Account {
    pub fn calling() -> Result<Self> {
        let Caller::Account { id: member, .. } = caller()? else {
            return Err(deny("Use an account session or API key"));
        };
        Ok(Self {
            member,
            claim_id: caller_storage::get(CLAIM_ACCOUNT)?,
        })
    }

    pub fn granted_secret<'a>(&self, id: &'a str, host: &str) -> Result<Option<Id<'a>>> {
        let id = Id::try_from(id)?;
        Ok(secret::owner(id.0, host)?.map(|_| id))
    }

    // The guest sees the API key's creator. Caller storage belongs to the key's account.
    pub fn claim_id(&mut self) -> Result<&str> {
        match &mut self.claim_id {
            Some(id) => Ok(id),
            slot @ None => {
                let mut bytes = [0; 16];
                random(&mut bytes);
                let id = hex::encode(bytes);
                caller_storage::set(CLAIM_ACCOUNT, &id)?;
                Ok(slot.insert(id))
            }
        }
    }
}
