use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub seed: u64,
    pub start_ms: i64,
    pub days: f64,
    pub cluster: Cluster,
    pub people: People,
    pub actions: Actions,
    pub deployments: Deployments,
    pub instances: Instances,
    pub nodes: Nodes,
    pub chunks: Chunks,
    pub operators: Operators,
    pub leader: Leader,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operators {
    pub count: u32,
    pub start_day: f64,
    pub updates_per_day_median: f64,
    pub updates_per_day_sigma: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cluster {
    pub spaces: u32,
    pub nodes: u32,
    pub deployments: u32,
    pub secrets_per_space: u32,
    pub plain_values_per_space: u32,
    pub assets_per_space: u32,
    pub ramp_days: f64,
    pub new_nodes_per_30_days: f64,
    pub new_people_per_30_days: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct People {
    pub admins: u32,
    pub developers: u32,
    pub spaces_per_developer: u32,
    pub actions_per_day: f64,
    pub workday_start_hour: f64,
    pub workday_hours: f64,
    pub weekend_activity: f64,
    pub time_zone_spread_hours: f64,
    pub session_days: f64,
    pub agent_runs_per_day: f64,
    pub agent_steps_mean: f64,
    pub agent_step_minutes_mean: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actions {
    pub edit_config: f64,
    pub deploy: f64,
    pub restart: f64,
    pub stop_start: f64,
    pub create_deployment: f64,
    pub delete_deployment: f64,
    pub create_secret: f64,
    pub edit_secret: f64,
    pub delete_secret: f64,
    pub edit_plain_value: f64,
    pub upload_asset: f64,
    pub delete_asset: f64,
    pub save_preferences: f64,
    pub edit_node: f64,
    pub edit_profile: f64,
    pub edit_grant: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replicas {
    pub count: u32,
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deployments {
    pub replicas: Vec<Replicas>,
    pub env_vars_median: f64,
    pub remote_image_share: f64,
    pub service_account_share: f64,
    pub draining_share: f64,
    pub service_writes_per_day: f64,
    pub build_minutes_median: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instances {
    pub prepare_steps: u32,
    pub prepare_seconds_median: f64,
    pub drain_seconds_median: f64,
    pub stop_seconds_median: f64,
    pub crashes_per_day: f64,
    pub flaky_share: f64,
    pub flaky_crashes_per_day: f64,
    pub restart_seconds_median: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nodes {
    pub blips_per_day: f64,
    pub blip_seconds_median: f64,
    pub failures_per_year: f64,
    pub outage_minutes_median: f64,
    pub release_every_days: f64,
    pub release_rollout_hours: f64,
    pub reported_status_every_hours: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chunks {
    pub log_chunks_per_instance_per_day: f64,
    pub log_chunks_per_node_per_day: f64,
    pub log_retention_days: f64,
    pub deployment_metrics_chunks_per_deployment_per_day: f64,
    pub node_metrics_chunks_per_node_per_day: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leader {
    pub epoch: u64,
    pub block_interval_ms: u32,
    pub max_events_per_block: u32,
    pub clock_skew_ms: u32,
    pub seal_signature_bytes: u32,
    pub event_signature_bytes: u32,
}

pub const PRESETS: [&str; 5] = ["tiny", "small", "medium", "large", "xlarge"];

impl Config {
    pub fn preset(name: &str) -> Option<Config> {
        let small = Config::small();
        match name {
            "tiny" => Some(Config {
                days: 3.0,
                cluster: Cluster {
                    spaces: 2,
                    nodes: 2,
                    deployments: 4,
                    ramp_days: 0.5,
                    ..small.cluster
                },
                ..small
            }),
            "small" => Some(small),
            "medium" => Some(Config::medium()),
            "large" => Some(Config::large()),
            "xlarge" => Some(Config::xlarge()),
            _ => None,
        }
    }

    fn small() -> Config {
        Config {
            seed: 1,
            start_ms: 1_799_020_800_000,
            days: 175.0,
            cluster: Cluster {
                spaces: 3,
                nodes: 3,
                deployments: 20,
                secrets_per_space: 12,
                plain_values_per_space: 4,
                assets_per_space: 6,
                ramp_days: 14.0,
                new_nodes_per_30_days: 0.0,
                new_people_per_30_days: 0.0,
            },
            people: People {
                admins: 1,
                developers: 1,
                spaces_per_developer: 3,
                actions_per_day: 2.5,
                workday_start_hour: 9.0,
                workday_hours: 9.0,
                weekend_activity: 0.3,
                time_zone_spread_hours: 0.0,
                session_days: 7.0,
                agent_runs_per_day: 0.2,
                agent_steps_mean: 10.0,
                agent_step_minutes_mean: 3.0,
            },
            actions: Actions {
                edit_config: 2.0,
                deploy: 5.0,
                restart: 0.7,
                stop_start: 0.3,
                create_deployment: 0.1,
                delete_deployment: 0.05,
                create_secret: 0.15,
                edit_secret: 0.1,
                delete_secret: 0.1,
                edit_plain_value: 0.05,
                upload_asset: 1.2,
                delete_asset: 0.25,
                save_preferences: 0.6,
                edit_node: 0.25,
                edit_profile: 0.03,
                edit_grant: 0.1,
            },
            deployments: Deployments {
                replicas: vec![
                    Replicas {
                        count: 1,
                        weight: 0.8,
                    },
                    Replicas {
                        count: 2,
                        weight: 0.15,
                    },
                    Replicas {
                        count: 3,
                        weight: 0.05,
                    },
                ],
                env_vars_median: 8.0,
                remote_image_share: 0.15,
                service_account_share: 0.1,
                draining_share: 0.3,
                service_writes_per_day: 0.3,
                build_minutes_median: 3.0,
            },
            instances: Instances {
                prepare_steps: 3,
                prepare_seconds_median: 20.0,
                drain_seconds_median: 15.0,
                stop_seconds_median: 5.0,
                crashes_per_day: 0.01,
                flaky_share: 0.05,
                flaky_crashes_per_day: 0.5,
                restart_seconds_median: 20.0,
            },
            nodes: Nodes {
                blips_per_day: 0.55,
                blip_seconds_median: 20.0,
                failures_per_year: 2.0,
                outage_minutes_median: 20.0,
                release_every_days: 10.0,
                release_rollout_hours: 6.0,
                reported_status_every_hours: 720.0,
            },
            chunks: Chunks {
                log_chunks_per_instance_per_day: 0.25,
                log_chunks_per_node_per_day: 0.1,
                log_retention_days: 120.0,
                deployment_metrics_chunks_per_deployment_per_day: 0.065,
                node_metrics_chunks_per_node_per_day: 0.06,
            },
            operators: Operators {
                count: 0,
                start_day: 1.0,
                updates_per_day_median: 300.0,
                updates_per_day_sigma: 0.8,
            },
            leader: Leader {
                epoch: 1,
                block_interval_ms: 5,
                max_events_per_block: 1000,
                clock_skew_ms: 50,
                seal_signature_bytes: 64,
                event_signature_bytes: 0,
            },
        }
    }

    fn medium() -> Config {
        let small = Config::small();
        Config {
            days: 60.0,
            cluster: Cluster {
                spaces: 12,
                nodes: 25,
                deployments: 400,
                secrets_per_space: 25,
                plain_values_per_space: 10,
                assets_per_space: 15,
                ramp_days: 5.0,
                new_nodes_per_30_days: 2.0,
                new_people_per_30_days: 1.0,
            },
            people: People {
                admins: 3,
                developers: 25,
                spaces_per_developer: 2,
                time_zone_spread_hours: 6.0,
                agent_runs_per_day: 0.6,
                ..small.people
            },
            deployments: Deployments {
                replicas: vec![
                    Replicas {
                        count: 1,
                        weight: 0.55,
                    },
                    Replicas {
                        count: 2,
                        weight: 0.3,
                    },
                    Replicas {
                        count: 3,
                        weight: 0.1,
                    },
                    Replicas {
                        count: 6,
                        weight: 0.05,
                    },
                ],
                ..small.deployments
            },
            nodes: Nodes {
                reported_status_every_hours: 24.0,
                ..small.nodes
            },
            chunks: Chunks {
                log_chunks_per_instance_per_day: 1.0,
                log_chunks_per_node_per_day: 2.0,
                log_retention_days: 14.0,
                deployment_metrics_chunks_per_deployment_per_day: 1.0,
                node_metrics_chunks_per_node_per_day: 1.0,
            },
            ..small
        }
    }

    fn large() -> Config {
        let medium = Config::medium();
        Config {
            days: 30.0,
            cluster: Cluster {
                spaces: 40,
                nodes: 150,
                deployments: 3000,
                secrets_per_space: 40,
                plain_values_per_space: 15,
                assets_per_space: 25,
                ramp_days: 3.0,
                new_nodes_per_30_days: 10.0,
                new_people_per_30_days: 5.0,
            },
            people: People {
                admins: 6,
                developers: 140,
                spaces_per_developer: 2,
                time_zone_spread_hours: 10.0,
                ..medium.people
            },
            ..medium
        }
    }

    fn xlarge() -> Config {
        let large = Config::large();
        Config {
            days: 60.0,
            cluster: Cluster {
                spaces: 60,
                nodes: 250,
                deployments: 5000,
                ..large.cluster
            },
            people: People {
                admins: 8,
                developers: 250,
                ..large.people
            },
            operators: Operators {
                count: 40,
                start_day: 4.0,
                updates_per_day_median: 400.0,
                updates_per_day_sigma: 0.8,
            },
            ..large
        }
    }

    pub fn check(&self) -> Result<(), String> {
        let positive = [
            ("days", self.days),
            ("people.workday_hours", self.people.workday_hours),
            ("people.session_days", self.people.session_days),
            ("people.agent_steps_mean", self.people.agent_steps_mean),
            (
                "people.agent_step_minutes_mean",
                self.people.agent_step_minutes_mean,
            ),
            (
                "deployments.env_vars_median",
                self.deployments.env_vars_median,
            ),
            (
                "deployments.build_minutes_median",
                self.deployments.build_minutes_median,
            ),
            (
                "instances.prepare_seconds_median",
                self.instances.prepare_seconds_median,
            ),
            (
                "instances.drain_seconds_median",
                self.instances.drain_seconds_median,
            ),
            (
                "instances.stop_seconds_median",
                self.instances.stop_seconds_median,
            ),
            (
                "instances.restart_seconds_median",
                self.instances.restart_seconds_median,
            ),
            ("nodes.blip_seconds_median", self.nodes.blip_seconds_median),
            (
                "nodes.outage_minutes_median",
                self.nodes.outage_minutes_median,
            ),
            ("nodes.release_every_days", self.nodes.release_every_days),
            (
                "nodes.reported_status_every_hours",
                self.nodes.reported_status_every_hours,
            ),
            ("chunks.log_retention_days", self.chunks.log_retention_days),
            (
                "operators.updates_per_day_median",
                self.operators.updates_per_day_median,
            ),
        ];
        for (name, value) in positive {
            if !(value > 0.0 && value.is_finite()) {
                return Err(format!("{name} is not a positive number"));
            }
        }
        let actions = &self.actions;
        let rates = [
            ("cluster.ramp_days", self.cluster.ramp_days),
            ("operators.start_day", self.operators.start_day),
            (
                "operators.updates_per_day_sigma",
                self.operators.updates_per_day_sigma,
            ),
            (
                "cluster.new_nodes_per_30_days",
                self.cluster.new_nodes_per_30_days,
            ),
            (
                "cluster.new_people_per_30_days",
                self.cluster.new_people_per_30_days,
            ),
            ("people.actions_per_day", self.people.actions_per_day),
            ("people.workday_start_hour", self.people.workday_start_hour),
            ("people.weekend_activity", self.people.weekend_activity),
            (
                "people.time_zone_spread_hours",
                self.people.time_zone_spread_hours,
            ),
            ("people.agent_runs_per_day", self.people.agent_runs_per_day),
            ("actions.edit_config", actions.edit_config),
            ("actions.deploy", actions.deploy),
            ("actions.restart", actions.restart),
            ("actions.stop_start", actions.stop_start),
            ("actions.create_deployment", actions.create_deployment),
            ("actions.delete_deployment", actions.delete_deployment),
            ("actions.create_secret", actions.create_secret),
            ("actions.edit_secret", actions.edit_secret),
            ("actions.delete_secret", actions.delete_secret),
            ("actions.edit_plain_value", actions.edit_plain_value),
            ("actions.upload_asset", actions.upload_asset),
            ("actions.delete_asset", actions.delete_asset),
            ("actions.save_preferences", actions.save_preferences),
            ("actions.edit_node", actions.edit_node),
            ("actions.edit_profile", actions.edit_profile),
            ("actions.edit_grant", actions.edit_grant),
            (
                "deployments.remote_image_share",
                self.deployments.remote_image_share,
            ),
            (
                "deployments.service_account_share",
                self.deployments.service_account_share,
            ),
            (
                "deployments.draining_share",
                self.deployments.draining_share,
            ),
            (
                "deployments.service_writes_per_day",
                self.deployments.service_writes_per_day,
            ),
            ("instances.crashes_per_day", self.instances.crashes_per_day),
            ("instances.flaky_share", self.instances.flaky_share),
            (
                "instances.flaky_crashes_per_day",
                self.instances.flaky_crashes_per_day,
            ),
            ("nodes.blips_per_day", self.nodes.blips_per_day),
            ("nodes.failures_per_year", self.nodes.failures_per_year),
            (
                "nodes.release_rollout_hours",
                self.nodes.release_rollout_hours,
            ),
            (
                "chunks.log_chunks_per_instance_per_day",
                self.chunks.log_chunks_per_instance_per_day,
            ),
            (
                "chunks.log_chunks_per_node_per_day",
                self.chunks.log_chunks_per_node_per_day,
            ),
            (
                "chunks.deployment_metrics_chunks_per_deployment_per_day",
                self.chunks.deployment_metrics_chunks_per_deployment_per_day,
            ),
            (
                "chunks.node_metrics_chunks_per_node_per_day",
                self.chunks.node_metrics_chunks_per_node_per_day,
            ),
        ];
        for (name, value) in rates {
            if !(value >= 0.0 && value.is_finite()) {
                return Err(format!("{name} is not a number of at least 0"));
            }
        }
        let shares = [
            ("people.weekend_activity", self.people.weekend_activity),
            (
                "deployments.remote_image_share",
                self.deployments.remote_image_share,
            ),
            (
                "deployments.service_account_share",
                self.deployments.service_account_share,
            ),
            (
                "deployments.draining_share",
                self.deployments.draining_share,
            ),
            ("instances.flaky_share", self.instances.flaky_share),
        ];
        for (name, value) in shares {
            if value > 1.0 {
                return Err(format!("{name} is a share above 1"));
            }
        }
        if self.people.workday_start_hour + self.people.workday_hours > 24.0 {
            return Err("the working day ends after midnight".into());
        }
        if self.cluster.spaces == 0 || self.cluster.nodes == 0 {
            return Err("a cluster has a space and a node".into());
        }
        if self.people.admins == 0 {
            return Err("a cluster has an admin".into());
        }
        if self.people.spaces_per_developer == 0 {
            return Err("a developer is a member of a space".into());
        }
        if self.deployments.replicas.is_empty()
            || self.deployments.replicas.iter().any(|replicas| {
                replicas.count == 0 || replicas.weight.is_nan() || replicas.weight < 0.0
            })
            || self
                .deployments
                .replicas
                .iter()
                .all(|replicas| replicas.weight == 0.0)
        {
            return Err("deployments.replicas states a count of at least 1 with a weight".into());
        }
        if self.instances.prepare_steps == 0 {
            return Err("instances.prepare_steps is at least 1".into());
        }
        if self.leader.block_interval_ms == 0 || self.leader.max_events_per_block == 0 {
            return Err("a block has an interval and holds an event".into());
        }
        if self.leader.seal_signature_bytes == 0 {
            return Err("the seal of a block has a signature".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_a_valid_config_and_reads_back_from_its_toml() {
        for name in PRESETS {
            let config = Config::preset(name).expect("a preset");
            assert_eq!(config.check(), Ok(()), "{name}");
            let text = toml::to_string(&config).expect("written");
            let read: Config = toml::from_str(&text).expect("read");
            assert_eq!(read, config, "{name}");
        }
        assert_eq!(Config::preset("huge"), None);
    }

    #[test]
    fn a_config_with_a_field_it_does_not_know_or_a_bad_value_is_refused() {
        let text = toml::to_string(&Config::preset("tiny").expect("a preset")).expect("written");
        let unknown = text.replacen("seed = 1", "seed = 1\nnodes = 3", 1);
        assert!(toml::from_str::<Config>(&unknown).is_err());
        let mut config = Config::preset("tiny").expect("a preset");
        config.days = 0.0;
        assert!(config.check().is_err());
        let mut config = Config::preset("tiny").expect("a preset");
        config.people.workday_start_hour = 20.0;
        assert!(config.check().is_err());
        let mut config = Config::preset("tiny").expect("a preset");
        config.deployments.replicas.clear();
        assert!(config.check().is_err());
    }
}
