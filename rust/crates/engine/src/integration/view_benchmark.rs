//! Repeatable, local engine workload. It includes validation, state publication,
//! encoding the log and replaying each encoded block in a fresh store.
use super::*;
use std::time::Instant;

#[test]
#[ignore = "measure an optimized build with --ignored --nocapture"]
fn measure_status_and_deployment_blocks() -> Result<()> {
    let (file, mut engine) = File::create("view-perf");
    let mut w = engine.open_block(1, 1)?;
    fixture(
        &mut w,
        vec![
            Mutation::Create(space(1, "default").into()),
            Mutation::Create(config().into()),
            Mutation::Create(allow_nodes().into()),
            Mutation::Create(crate::tests::source(&[1]).into()),
        ],
    )?;
    let mut deployment = crate::tests::deployment(0, 1, 1);
    for i in 0..32 {
        deployment
            .redacted
            .spec
            .as_container_mut()
            .container
            .runtime
            .env_vars
            .insert(
                EnvKey(format!("OPTION_{i}")),
                ContainerRuntimeEnvVars::LiteralEnv(LiteralEnv {
                    value: "configuration value".into(),
                }),
            );
    }
    w.submit(
        op(vec![Mutation::Create(deployment.clone().into())]),
        |_, _| Ok(()),
    )?;
    deployment.unredacted.id = 2;
    let mut log = Log::default();
    let first = w.commit(&mut log)?;
    let mut history = vec![vec![]];
    encode_block(&first, &mut history[0]);
    const BLOCKS: u32 = 200;
    const BATCH: u32 = 25;
    let start = Instant::now();
    for i in 0..BLOCKS {
        let mut w = engine.open_block(1, 2 + i64::from(i))?;
        for j in 1..=BATCH {
            fixture(
                &mut w,
                vec![scheduler::status(2, i * BATCH + j, RunningStatus::Running)],
            )?;
        }
        deployment.unredacted.scheduling.restart_generation = i + 1;
        fixture(
            &mut w,
            vec![Mutation::Update {
                entity: deployment.clone().into(),
                version: i + 2,
            }],
        )?;
        let block = w.commit(&mut log)?;
        let mut bytes = Vec::new();
        encode_block(&block, &mut bytes);
        history.push(bytes);
    }
    eprintln!("write {} us", start.elapsed().as_micros());
    let last = engine.head().unwrap().seal.clone();
    drop(engine);
    drop(file);
    let (_other, mut restored) = File::create("view-replay");
    let start = Instant::now();
    for bytes in &history {
        restored.replay_encoded(bytes)?;
    }
    eprintln!("replay {} us", start.elapsed().as_micros());
    assert_eq!(restored.head().unwrap().seal, last);
    Ok(())
}
