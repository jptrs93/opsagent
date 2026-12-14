use std::collections::BTreeSet;

use clustersim::blocklog::{decode_block, encode_block};
use clustersim::check::Checker;
use clustersim::types::EntityType;
use clustersim::{Config, run};
use datamodel::block::{AuthorKind, Block};

fn blocks(config: &Config) -> Vec<Block> {
    let mut blocks = Vec::new();
    run(config, &mut |block| {
        blocks.push(block);
        Ok(())
    })
    .expect("a run");
    blocks
}

fn checked(blocks: &[Block]) -> Checker {
    let mut checker = Checker::new();
    for block in blocks {
        let mut bytes = Vec::new();
        encode_block(block, &mut bytes);
        assert_eq!(decode_block(&bytes).as_ref(), Ok(block));
        checker
            .block(block, bytes.len() as u64)
            .expect("a log that keeps its rules");
    }
    checker
}

#[test]
fn a_run_is_determined_by_its_config() {
    let config = Config::preset("tiny").expect("a preset");
    let first = blocks(&config);
    assert!(first.len() > 100, "{}", first.len());
    assert_eq!(first, blocks(&config));
    let other = Config { seed: 2, ..config };
    assert_ne!(first, blocks(&other));
}

#[test]
fn a_small_cluster_over_two_weeks_keeps_the_rules_of_a_log_and_writes_each_kind_of_entity() {
    let config = Config {
        days: 14.0,
        ..Config::preset("small").expect("a preset")
    };
    let blocks = blocks(&config);
    let checker = checked(&blocks);
    let summary = &checker.summary;
    assert_eq!(summary.blocks, blocks.len() as u64);
    assert!(summary.last_time - summary.first_time > 13 * 86_400_000);
    let written: BTreeSet<u32> = summary.types.keys().copied().collect();
    for entity_type in [
        EntityType::Deployment,
        EntityType::Instance,
        EntityType::Node,
        EntityType::Secret,
        EntityType::Asset,
        EntityType::AssetContent,
        EntityType::User,
        EntityType::UserSession,
        EntityType::AgentSession,
        EntityType::InstanceStatus,
        EntityType::NodeObservedStatus,
        EntityType::NodeReportedStatus,
        EntityType::LogChunk,
    ] {
        assert!(
            written.contains(&(entity_type as u32)),
            "{}",
            entity_type.name()
        );
    }
    let instances = &summary.types[&(EntityType::Instance as u32)];
    assert!(instances.updates >= instances.creates, "instances end");
    let statuses = &summary.types[&(EntityType::InstanceStatus as u32)];
    assert!(
        statuses.updates > 3 * statuses.creates,
        "statuses follow their instances"
    );
}

#[test]
fn a_larger_cluster_with_failures_and_growth_keeps_the_rules_of_a_log() {
    let mut config = Config {
        days: 8.0,
        ..Config::preset("medium").expect("a preset")
    };
    config.cluster.nodes = 6;
    config.cluster.deployments = 60;
    config.cluster.new_nodes_per_30_days = 60.0;
    config.cluster.new_people_per_30_days = 30.0;
    config.nodes.failures_per_year = 200.0;
    config.instances.crashes_per_day = 2.0;
    config.leader.max_events_per_block = 2;
    config.leader.event_signature_bytes = 64;
    let blocks = blocks(&config);
    let checker = checked(&blocks);
    let summary = &checker.summary;
    assert!(summary.types[&(EntityType::Node as u32)].creates > 6);
    assert!(summary.core.max_mutations > 1);
    assert!(blocks.iter().all(|block| {
        [&block.core, &block.reported]
            .into_iter()
            .flatten()
            .map(|stream| stream.events.len())
            .sum::<usize>()
            <= 2
    }));
}

#[test]
fn an_operator_gives_its_deployment_a_long_history_written_in_its_instance_session() {
    let mut config = Config::preset("tiny").expect("a preset");
    config.operators.count = 1;
    config.operators.start_day = 1.0;
    config.operators.updates_per_day_median = 500.0;
    config.operators.updates_per_day_sigma = 0.0;
    config.deployments.replicas = vec![clustersim::config::Replicas {
        count: 1,
        weight: 1.0,
    }];
    let blocks = blocks(&config);
    let checker = checked(&blocks);
    let deployments = &checker.summary.types[&(EntityType::Deployment as u32)];
    assert!(
        deployments.most_versions > 500,
        "{}",
        deployments.most_versions
    );
    let by_service_account = checker.summary.authors[&(
        AuthorKind::ServiceAccount as u32,
        datamodel::operation_id::client::ENTITY_WRITES,
    )];
    assert!(by_service_account > 500, "{by_service_account}");
}
