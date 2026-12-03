use anyhow::{Context, Result, bail};
use std::{fmt, str::FromStr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub owner: String,
    pub name: String,
}

impl Address {
    /// Refused unless `name` is a service's name within its account.
    pub fn check_name(name: &str) -> Result<()> {
        if !Self::part(name) {
            bail!("a service name uses lowercase letters, digits, `-` and `_`, got {name:?}");
        }
        Ok(())
    }

    fn part(part: &str) -> bool {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    }
}

impl FromStr for Address {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let (owner, name) = text
            .split_once('/')
            .context("a service address is owner/service")?;
        if !Self::part(owner) || !Self::part(name) {
            bail!(
                "a service address is owner/service, using lowercase letters, digits, `-` and `_`"
            );
        }
        Ok(Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}
