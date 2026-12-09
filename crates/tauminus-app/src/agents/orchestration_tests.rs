// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

fn saved(id: ProjectId) -> orchestration::RunProject {
    orchestration::RunProject::fixture(id, HostRef::Local, "/srv/web")
}

fn orchestration_parent(
    world: &World,
    n: u8,
    project_id: ProjectId,
) -> (orchestration::RunGrant, SessionId) {
    let host = HostRef::Local;
    let launch = token(n);
    let (key, slot) = world.agents.reserve_plain(&host, &launch).unwrap();
    let mut start = request(&host);
    start.project = Some(project_id.clone());
    let stream = open(world);
    let grant = world
        .agents
        .record_parent_run(
            orchestration::ParentOpened {
                request: start,
                key,
                launch,
                conversation: None,
                mode: AgentMode::Supervised,
                stream,
            },
            &saved(project_id),
        )
        .unwrap();
    world
        .agents
        .stream_started(
            slot,
            stream,
            &StreamHandle::default(),
            &Screens::default(),
            size(),
        )
        .unwrap();
    (grant, stream)
}

#[tokio::test]
async fn orchestration_charges_projects_across_parents_and_rechecks_revoke_and_exit() {
    use super::super::orchestration::GrantError;
    let world = world();
    let (a, stream_a) = orchestration_parent(&world, 1, project());
    let (b, stream_b) = orchestration_parent(&world, 2, project());
    let other_project = ProjectId::parse("other").unwrap();
    let (other, _) = orchestration_parent(&world, 3, other_project.clone());
    assert!(matches!(
        a.reserve_worker(&token(80), AgentMode::FullAccess),
        Err(GrantError::Mode)
    ));
    let reserve =
        |g: &orchestration::RunGrant, n| g.reserve_worker(&token(n), AgentMode::Supervised);
    let first = reserve(&a, 10).unwrap();
    let queued = reserve(&b, 11).unwrap();
    let third = reserve(&a, 12).unwrap();
    let fourth = reserve(&a, 13).unwrap();
    assert!(matches!(reserve(&b, 14), Err(GrantError::Limit)));
    let independent = reserve(&other, 15).unwrap();
    assert!(
        independent
            .dispatch(&saved(other_project.clone()), |key, scope| {
                assert_eq!(key.host, HostRef::Local);
                assert_eq!(scope.project, other_project);
                assert_eq!(scope.mode, AgentMode::Supervised);
                false
            })
            .unwrap()
            .is_none()
    );
    assert!(world.agents.revoke_foreground_orchestration(stream_b));
    assert!(!world.agents.revoke_foreground_orchestration(stream_b));
    assert!(matches!(
        queued.dispatch(&saved(project()), |_, _| panic!(
            "revoked worker reached receiver"
        )),
        Err(GrantError::Parent)
    ));
    let replacement = reserve(&a, 14).unwrap();
    drop(replacement);
    drop(fourth);
    let admitted = first
        .dispatch(&saved(project()), |_, scope| {
            assert_eq!(scope.project, project());
            true
        })
        .unwrap()
        .unwrap();
    world.agents.stream_ended(stream_a);
    assert!(matches!(
        third.dispatch(&saved(project()), |_, _| panic!(
            "ended parent reached receiver"
        )),
        Err(GrantError::Parent)
    ));
    assert!(matches!(reserve(&a, 16), Err(GrantError::Parent)));
    let (next, _) = orchestration_parent(&world, 4, project());
    world
        .agents
        .set_project_worker_limit(project(), std::num::NonZeroUsize::new(1).unwrap());
    assert!(matches!(reserve(&next, 17), Err(GrantError::Limit)));
    admitted.failed_before_start();
    assert!(reserve(&next, 17).is_ok());
}

#[tokio::test]
async fn orchestration_concurrent_workers_hold_the_slot_until_the_recorded_worker_exits() {
    use super::super::orchestration::GrantError;
    let world = world();
    let (parent, _) = orchestration_parent(&world, 1, project());
    let start = std::sync::Barrier::new(9);
    let slots = std::thread::scope(|threads| {
        let joins: Vec<_> = (10..18)
            .map(|n| {
                let parent = &parent;
                let start = &start;
                threads.spawn(move || {
                    start.wait();
                    (n, parent.reserve_worker(&token(n), AgentMode::Supervised))
                })
            })
            .collect();
        start.wait();
        joins
            .into_iter()
            .map(|j| j.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(slots.iter().filter(|(_, r)| r.is_ok()).count(), 4);
    assert_eq!(
        slots
            .iter()
            .filter(|(_, r)| matches!(r, Err(GrantError::Limit)))
            .count(),
        4
    );
    let (n, slot) = slots
        .into_iter()
        .find_map(|(n, r)| r.ok().map(|s| (n, s)))
        .unwrap();
    let launch = token(n);
    let (key, attach) = world
        .agents
        .reserve_plain(&HostRef::Local, &launch)
        .unwrap();
    let receipt = slot
        .dispatch(&saved(project()), |expected, _| {
            assert_eq!(expected, &key);
            true
        })
        .unwrap()
        .unwrap();
    world
        .agents
        .record_plain(
            request(&HostRef::Local),
            key,
            launch,
            None,
            Some(AgentMode::Supervised),
        )
        .unwrap();
    let stream = open(&world);
    receipt
        .bind_stream(stream, &StreamHandle::default())
        .unwrap();
    world
        .agents
        .stream_started(
            attach,
            stream,
            &StreamHandle::default(),
            &Screens::default(),
            size(),
        )
        .unwrap();
    receipt.failed_before_start();
    world
        .agents
        .set_project_worker_limit(project(), std::num::NonZeroUsize::new(1).unwrap());
    assert!(matches!(
        parent.reserve_worker(&token(35), AgentMode::Supervised),
        Err(GrantError::Limit)
    ));
    world.agents.stream_ended(stream);
    assert!(
        parent
            .reserve_worker(&token(35), AgentMode::Supervised)
            .is_ok()
    );
}

#[tokio::test]
async fn orchestration_same_key_replacement_rejects_old_stream_grant_and_reservation() {
    use orchestration::GrantError;
    let world = world();
    let (first, old_stream) = orchestration_parent(&world, 1, project());
    let queued = first
        .reserve_worker(&token(8), AgentMode::Supervised)
        .unwrap();
    world.agents.stream_ended(old_stream);
    let (second, new_stream) = orchestration_parent(&world, 1, project());
    let fresh = second
        .reserve_worker(&token(8), AgentMode::Supervised)
        .unwrap();
    first.revoke();
    world.agents.stream_ended(old_stream);
    assert!(!world.agents.revoke_foreground_orchestration(old_stream));
    assert!(matches!(
        queued.dispatch(&saved(project()), |_, _| panic!(
            "stale reservation reached the receiver"
        )),
        Err(GrantError::Parent)
    ));
    assert!(matches!(
        first.reserve_worker(&token(11), AgentMode::Supervised),
        Err(GrantError::Parent)
    ));
    let admitted = fresh
        .dispatch(&saved(project()), |_, scope| {
            assert_eq!(scope.folder, "/srv/web");
            true
        })
        .unwrap()
        .unwrap();
    assert!(world.agents.revoke_foreground_orchestration(new_stream));
    admitted.failed_before_start();
}

#[tokio::test]
async fn orchestration_link_loss_releases_queued_slots_and_cannot_recover_the_grant() {
    use orchestration::GrantError;
    let world = world();
    let (grant, _) = orchestration_parent(&world, 1, project());
    let queued = grant
        .reserve_worker(&token(8), AgentMode::Supervised)
        .unwrap();
    world
        .agents
        .set_project_worker_limit(project(), std::num::NonZeroUsize::new(1).unwrap());
    world.agents.link_lost(&HostRef::Local);
    world.agents.link_regained(&HostRef::Local);
    let (next, _) = orchestration_parent(&world, 2, project());
    let valid = next
        .reserve_worker(&token(8), AgentMode::Supervised)
        .unwrap();
    assert!(matches!(
        queued.dispatch(&saved(project()), |_, _| panic!(
            "lost parent reached the receiver"
        )),
        Err(GrantError::Parent)
    ));
    assert!(
        valid
            .dispatch(&saved(project()), |_, _| false)
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        grant.reserve_worker(&token(9), AgentMode::Supervised),
        Err(GrantError::Parent)
    ));
}

#[tokio::test]
async fn orchestration_stale_worker_receipt_and_exit_leave_the_replacement_charged() {
    let world = world();
    let (parent, _) = orchestration_parent(&world, 1, project());
    world
        .agents
        .set_project_worker_limit(project(), std::num::NonZeroUsize::new(1).unwrap());
    let launch = token(8);
    let saved = saved(project());
    let start = || {
        parent
            .reserve_worker(&launch, AgentMode::Supervised)
            .unwrap()
            .dispatch(&saved, |_, _| true)
            .unwrap()
            .unwrap()
    };
    let first = start();
    let old_stream = open(&world);
    first
        .bind_stream(old_stream, &StreamHandle::default())
        .unwrap();
    world.agents.stream_ended(old_stream);
    let replacement = start();
    let new_stream = open(&world);
    replacement
        .bind_stream(new_stream, &StreamHandle::default())
        .unwrap();
    first.failed_before_start();
    world.agents.stream_ended(old_stream);
    world.agents.stream_lost(new_stream);
    assert!(matches!(
        parent.reserve_worker(&token(7), AgentMode::Supervised),
        Err(orchestration::GrantError::Limit)
    ));
    world.agents.stream_ended(new_stream);
    assert!(
        parent
            .reserve_worker(&token(7), AgentMode::Supervised)
            .is_ok()
    );
}

#[tokio::test]
async fn orchestration_dispatch_rejects_a_different_project_or_folder_before_admission() {
    let world = world();
    let (parent, _) = orchestration_parent(&world, 1, project());
    for location in [
        saved(ProjectId::parse("different").unwrap()),
        orchestration::RunProject::fixture(project(), HostRef::Local, "/different"),
        orchestration::RunProject::fixture(project(), host("different"), "/srv/web"),
    ] {
        let worker = parent
            .reserve_worker(&token(7), AgentMode::Supervised)
            .unwrap();
        assert!(matches!(
            worker.dispatch(&location, |_, _| panic!("wrong scope reached receiver")),
            Err(orchestration::GrantError::Project)
        ));
    }
}

#[tokio::test]
async fn orchestration_a_closed_widget_does_not_release_an_unreaped_process() {
    let world = world();
    let (parent, _) = orchestration_parent(&world, 1, project());
    world.agents.set_project_worker_limit(project(), std::num::NonZeroUsize::new(1).unwrap());
    let receipt = parent.reserve_worker(&token(8), AgentMode::Supervised).unwrap()
        .dispatch(&saved(project()), |_, _| true).unwrap().unwrap();
    let (reaped, receiver) = tokio::sync::watch::channel(false);
    let stream = open(&world);
    receipt.bind_process(stream, &StreamHandle::default(), receiver).unwrap();
    world.agents.stream_ended(stream);
    assert!(matches!(parent.reserve_worker(&token(9), AgentMode::Supervised), Err(orchestration::GrantError::Limit)));
    reaped.send_replace(true);
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while parent.reserve_worker(&token(9), AgentMode::Supervised).is_err() { tokio::task::yield_now().await; }
    }).await.unwrap();
}
