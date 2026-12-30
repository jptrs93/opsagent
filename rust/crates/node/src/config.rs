//! Installation inputs. The release source stays local across role changes.
use anyhow::{Context, Result};
use application::local::persist;
use installer::Source;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::IpAddr,
    path::{Path, PathBuf},
};

/// These are the initial addresses and local settings in run.json.
/// A handover can change which services run without reinstalling the node.
#[derive(Serialize, Deserialize)]
#[serde(tag = "feed", rename_all = "snake_case")]
pub(super) enum Feed {
    /// Settings supplied at cluster creation.
    Host { options: Box<primary::Options> },
    /// Settings supplied at enrolment.
    Subscribe {
        cluster: String,
        release_url: String,
        recovery_endpoint: Option<String>,
        underlay_address: Option<IpAddr>,
        web_ca: Option<PathBuf>,
    },
}

impl Feed {
    pub(super) fn load(data: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(
            &fs::read(data.join("run.json"))
                .context("missing run.json, install or initialize the node first")?,
        )?)
    }

    pub(super) fn save(&self, data: &Path) -> Result<()> {
        persist(&data.join("run.json"), &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    pub(super) fn source(&self) -> Option<Source> {
        match self {
            Self::Host { options } => options.releases.clone().map(Source::Directory),
            Self::Subscribe {
                release_url,
                web_ca,
                ..
            } => Some(Source::Server {
                url: release_url.clone(),
                ca: web_ca.clone(),
            }),
        }
    }
}
