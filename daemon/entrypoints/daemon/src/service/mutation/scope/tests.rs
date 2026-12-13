use super::*;
use crate::service::mutation::tests::state;
use testresult::TestResult;

#[derive(Default)]
pub(super) struct Probe {
    pub(super) completed: Mutex<Vec<Vec<Effect>>>,
    stop: Mutex<Option<(&'static str, PathBuf)>>,
    reached: tokio::sync::Notify,
    resume: tokio::sync::Notify,
}

impl Probe {
    fn stop_at(&self, point: &'static str, path: PathBuf) {
        *self.stop.lock() = Some((point, path));
    }

    pub(super) async fn pause(&self, point: &str, path: &Path) {
        let should_stop = {
            let mut stop = self.stop.lock();
            if stop.as_ref().is_some_and(|(at, target)| *at == point && target == path) {
                stop.take();
                true
            } else {
                false
            }
        };
        if should_stop {
            self.reached.notify_one();
            self.resume.notified().await;
        }
    }

    async fn wait(&self) -> TestResult {
        tokio::time::timeout(std::time::Duration::from_secs(10), self.reached.notified()).await?;
        Ok(())
    }
}

#[tokio::test]
async fn mutation_publication_concurrent_overwrites_report_one_creation_test() -> TestResult {
    let (_dir, state) = state().await?;
    let publish = async |bytes: &[u8]| state.mutation.write("test", "/file", bytes, ConflictPolicy::Overwrite).await;
    let (a, b) = tokio::join!(publish(b"first"), publish(b"second"));
    a?;
    b?;
    let history = state.mutation.probe.completed.lock();
    assert_eq!(history.len(), 2);
    let effects = history.iter().flatten().collect::<Vec<_>>();
    assert_eq!(effects.len(), 2);
    assert_eq!(effects.iter().filter(|e| matches!(e, Effect::Published { replaced: None, .. })).count(), 1);
    assert_eq!(
        effects
            .iter()
            .filter(|e| matches!(
                e,
                Effect::Published {
                    replaced: Some(FsEntryKind::File),
                    ..
                }
            ))
            .count(),
        1
    );
    Ok(())
}

#[tokio::test]
async fn mutation_publication_failed_move_records_only_actual_destination_test() -> TestResult {
    let (_dir, state) = state().await?;
    let root = &state.conf.libraries[0].path;
    std::fs::write(root.join("source"), b"data")?;
    let source = state.mutation.target("test", "/source").await?;
    let target = state.mutation.target("test", "/file").await?;
    let actual = root.join("file (1)").to_str().unwrap().to_owned();
    let error = state
        .mutation
        .execute(CancellationToken::new(), move |scope| {
            Box::pin(async move {
                let outcome = MoveOutcome::SourceRetained {
                    dst: actual,
                    replaced: None,
                    error: omnius_pxna_engine::Error::new(omnius_pxna_engine::ErrorKind::IoError),
                };
                scope.record_publication(Some((&source, FsEntryKind::File)), &target, outcome)
            })
        })
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::IoError);
    let history = state.mutation.probe.completed.lock();
    assert_eq!(history.len(), 1);
    assert!(matches!(&history[0][..], [Effect::Published { dst, .. }] if dst.requested.1 == "/file (1)"));
    Ok(())
}

#[tokio::test]
async fn mutation_publication_drop_after_admission_finishes_write_test() -> TestResult {
    let (_dir, state) = state().await?;
    let service = &state.mutation;
    let file = state.conf.libraries[0].path.join("file");
    service.probe.stop_at("admitted", file.clone());
    let (_, mut upload) = service.staging("test", "/file", ConflictPolicy::Fail).await?;
    upload.write_all(b"new").await?;
    let (send, received) = tokio::sync::oneshot::channel();
    {
        let request = service.commit_write(upload, move || {
            let _ = send.send(());
        });
        tokio::pin!(request);
        assert!(futures::poll!(&mut request).is_pending());
        service.probe.wait().await?;
    }
    service.probe.resume.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(5), received).await??;
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while service.probe.completed.lock().is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert_eq!(std::fs::read(file)?, b"new");
    assert!(service.commit.try_lock().is_ok());
    let history = service.probe.completed.lock();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].len(), 1);
    Ok(())
}

#[tokio::test]
async fn mutation_scope_cancel_before_commit_and_discard_skip_test() -> TestResult {
    let (_dir, state) = state().await?;
    let service = &state.mutation;
    let root = &state.conf.libraries[0].path;
    let (_, stage) = service.staging("test", "/file", ConflictPolicy::Fail).await?;
    drop(stage);
    assert!(service.probe.completed.lock().is_empty());
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = service
        .execute(cancel, |scope| Box::pin(async move { scope.create_folder("test", "/folder", false).await }))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::Cancelled);
    assert!(!root.join("folder").exists());
    std::fs::write(root.join("file"), b"old")?;
    service.write("test", "/file", b"new", ConflictPolicy::Skip).await?;
    assert_eq!(std::fs::read(root.join("file"))?, b"old");
    let history = service.probe.completed.lock();
    assert_eq!(history.len(), 2);
    assert!(history.iter().all(Vec::is_empty));
    Ok(())
}

#[tokio::test]
async fn mutation_scope_cancel_after_admission_stops_next_commit_test() -> TestResult {
    let (_dir, state) = state().await?;
    let service = state.mutation.clone();
    let root = &state.conf.libraries[0].path;
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let (_, mut upload) = service.staging("test", "/file", ConflictPolicy::Fail).await?;
    upload.write_all(b"saved").await?;
    service.probe.stop_at("admitted", root.join("file"));
    let task = tokio::spawn(async move {
        service
            .execute(token, move |scope| {
                Box::pin(async move {
                    scope.write(upload).await?;
                    scope.create_folder("test", "/next", false).await
                })
            })
            .await
    });
    state.mutation.probe.wait().await?;
    cancel.cancel();
    state.mutation.probe.resume.notify_one();
    assert_eq!(task.await?.unwrap_err().kind(), &ErrorKind::Cancelled);
    assert_eq!(std::fs::read(root.join("file"))?, b"saved");
    assert!(!root.join("next").exists());
    let history = state.mutation.probe.completed.lock();
    assert_eq!(history.len(), 1);
    assert!(matches!(&history[0][..], [Effect::Published { dst, .. }] if dst.requested.1 == "/file"));
    Ok(())
}

#[tokio::test]
async fn mutation_scope_parent_replaced_after_creation_test() -> TestResult {
    let (_dir, state) = state().await?;
    let service = state.mutation.clone();
    let root = &state.conf.libraries[0].path;
    service.probe.stop_at("create", root.join("one/two/three"));
    let task = tokio::spawn(async move {
        service
            .execute(CancellationToken::new(), |scope| {
                Box::pin(async move { scope.create_folder("test", "/one/two/three", true).await })
            })
            .await
    });
    state.mutation.probe.wait().await?;
    std::fs::rename(root.join("one"), root.join("original"))?;
    std::fs::create_dir_all(root.join("one/two"))?;
    state.mutation.probe.resume.notify_one();
    assert_eq!(task.await?.unwrap_err().kind(), &ErrorKind::SourceChanged);
    assert!(!root.join("one/two/three").exists());
    let history = state.mutation.probe.completed.lock();
    assert_eq!(history.len(), 1);
    assert!(matches!(&history[0][..], [Effect::Created {dst:a,..},Effect::Created {dst:b,..}] if a.requested.1 == "/one" && b.requested.1 == "/one/two"));
    Ok(())
}

#[tokio::test]
async fn mutation_scope_response_lookup_error_preserves_removal_test() -> TestResult {
    let (_dir, state) = state().await?;
    let service = &state.mutation;
    let root = &state.conf.libraries[0].path;
    std::fs::write(root.join("file"), b"old")?;
    let source = service.select("test", "/file", false, true).await?;
    let error = service
        .execute(CancellationToken::new(), move |scope| {
            Box::pin(async move {
                scope.remove(&source).await?;
                scope.service.entry("test", &source.resolved.path().to_nested_path_buf()).await
            })
        })
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::NotFound);
    assert!(!root.join("file").exists());
    let history = service.probe.completed.lock();
    assert_eq!(history.len(), 1);
    assert!(matches!(&history[0][..],[Effect::Removed {src, ..}] if src.requested.1 == "/file"));
    Ok(())
}

#[tokio::test]
async fn mutation_scope_replaced_upload_and_source_are_not_published_test() -> TestResult {
    let (_dir, state) = state().await?;
    let service = &state.mutation;
    let root = &state.conf.libraries[0].path;
    let (_, mut stage) = service.staging("test", "/dst", ConflictPolicy::Fail).await?;
    stage.write_all(b"mine").await?;
    let tmp = stage.path().to_owned();
    std::fs::rename(&tmp, root.join("detached"))?;
    std::fs::write(&tmp, b"else")?;
    assert_eq!(service.commit_write(stage, || {}).await.unwrap_err().kind(), &ErrorKind::SourceChanged);
    assert_eq!(std::fs::read(&tmp)?, b"else");
    std::fs::write(root.join("src"), b"old")?;
    let source = service.select("test", "/src", false, true).await?;
    let target = service.target("test", "/dst").await?.inspect().await?;
    std::fs::rename(root.join("src"), root.join("old"))?;
    std::fs::write(root.join("src"), b"new")?;
    let error = service
        .execute(CancellationToken::new(), move |scope| {
            Box::pin(async move { scope.transfer(&source, &target, true, ConflictPolicy::Fail).await })
        })
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::SourceChanged);
    assert_eq!(std::fs::read(root.join("src"))?, b"new");
    assert!(!root.join("dst").exists());
    let history = service.probe.completed.lock();
    assert_eq!(history.len(), 2);
    assert!(history.iter().all(Vec::is_empty));
    Ok(())
}

#[tokio::test]
async fn mutation_scope_conflict_tree_preserves_concurrent_arrivals_test() -> TestResult {
    for point in ["remove", "vacant"] {
        let (_dir, state) = state().await?;
        let service = state.mutation.clone();
        let root = &state.conf.libraries[0].path;
        std::fs::write(root.join("src"), b"replacement")?;
        std::fs::create_dir(root.join("dst"))?;
        for index in 0..128 {
            std::fs::write(root.join(format!("dst/{index}")), b"old")?;
        }
        let source = service.select("test", "/src", false, false).await?;
        let target = service.target("test", "/dst").await?.inspect().await?;
        service.probe.stop_at(point, root.join("dst"));
        let task = tokio::spawn(async move {
            service
                .execute(CancellationToken::new(), move |scope| {
                    Box::pin(async move { scope.transfer(&source, &target, false, ConflictPolicy::Overwrite).await })
                })
                .await
        });
        state.mutation.probe.wait().await?;
        let claimed = if point == "remove" { "/dst/c" } else { "/dst" };
        state.mutation.write("test", claimed, b"winner", ConflictPolicy::Fail).await?;
        state.mutation.probe.resume.notify_one();
        assert!(task.await?.is_err());
        assert_eq!(std::fs::read(root.join(&claimed[1..]))?, b"winner");
        let history = state.mutation.probe.completed.lock();
        assert_eq!(history.len(), 2);
        let removed = &history[1];
        assert_eq!(removed.len(), 128 + usize::from(point == "vacant"));
        let names: std::collections::HashSet<_> = removed
            .iter()
            .map(|effect| match effect {
                Effect::Removed { src, .. } => &src.requested.1,
                other => panic!("unexpected change {other:?}"),
            })
            .collect();
        assert_eq!(names.len(), removed.len());
        assert_eq!(names.iter().any(|name| name.as_str() == "/dst"), point == "vacant");
    }
    Ok(())
}

#[tokio::test]
async fn mutation_scope_overlapping_root_projection_test() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    std::fs::create_dir(root.join("sub"))?;
    let config = |id: &str, path: PathBuf| LibraryConfig {
        id: id.to_owned(),
        name: id.to_owned(),
        path,
        readonly: id != "primary",
    };
    let libraries = [
        config("primary", root.to_owned()),
        config("equal", root.to_owned()),
        config("nested", root.join("sub")),
        config("other", root.join("sub2")),
    ];
    let roots = Root::resolve(&libraries).await;
    let src = Target::new(&libraries[0], &root.join("sub")).await?;
    let tree = src.endpoint(&roots, &src.path, true);
    assert!(tree.views.contains(&("nested".into(), "/".into())));
    let dst = Target::new(&libraries[0], &root.join("sub/x")).await?;
    let alias = dst.endpoint(&roots, &root.join("sub/x (1)"), false);
    assert_eq!(alias.views.len(), 3);
    assert!(alias.views.contains(&("nested".into(), "/x (1)".into())));
    assert!(alias.views.contains(&("equal".into(), "/sub/x (1)".into())));
    assert!(!alias.views.iter().any(|(id, _)| id == "other"));
    Ok(())
}

#[tokio::test]
async fn mutation_scope_changed_tree_is_not_enumerated_again_test() -> TestResult {
    let (_dir, state) = state().await?;
    let service = &state.mutation;
    let root = &state.conf.libraries[0].path;
    std::fs::write(root.join("src"), b"new")?;
    std::fs::create_dir(root.join("dst"))?;
    let source = service.select("test", "/src", false, false).await?;
    let dst = service.target("test", "/dst").await?.inspect().await?;
    std::fs::rename(root.join("dst"), root.join("previous"))?;
    std::fs::create_dir(root.join("dst"))?;
    std::fs::write(root.join("dst/new"), b"keep")?;
    let error = service
        .execute(CancellationToken::new(), move |scope| {
            Box::pin(async move { scope.transfer(&source, &dst, false, ConflictPolicy::Overwrite).await })
        })
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::SourceChanged);
    assert_eq!(std::fs::read(root.join("dst/new"))?, b"keep");
    let history = service.probe.completed.lock();
    assert_eq!(history.len(), 1);
    assert!(history[0].is_empty());
    Ok(())
}

#[tokio::test]
async fn mutation_scope_large_tree_replacement_commits_each_entry_test() -> TestResult {
    let (_dir, state) = state().await?;
    let service = &state.mutation;
    let root = &state.conf.libraries[0].path;
    std::fs::write(root.join("src"), b"replacement")?;
    std::fs::create_dir_all(root.join("dst/inner"))?;
    for index in 0..256 {
        std::fs::write(root.join(format!("dst/inner/{index}")), b"old")?;
    }
    let source = service.select("test", "/src", false, false).await?;
    let dst = service.target("test", "/dst").await?.inspect().await?;
    service
        .execute(CancellationToken::new(), move |scope| {
            Box::pin(async move { scope.transfer(&source, &dst, false, ConflictPolicy::Overwrite).await })
        })
        .await?;
    assert_eq!(std::fs::read(root.join("dst"))?, b"replacement");
    let history = service.probe.completed.lock();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].len(), 259);
    assert!(matches!(&history[0][256..],[
        Effect::Removed {src:inner,..}, Effect::Removed {src:outer,..}, Effect::Published {dst,replaced:None}
    ] if inner.requested.1 == "/dst/inner" && outer.requested.1 == "/dst" && dst.requested.1 == "/dst"));
    Ok(())
}

#[tokio::test]
async fn mutation_scope_disconnect_between_parent_commits_test() -> TestResult {
    let (_dir, state) = state().await?;
    let service = &state.mutation;
    let root = &state.conf.libraries[0].path;
    service.probe.stop_at("create", root.join("one/two"));
    let mut request = models::CreateFolderRequest::new("/one/two".to_owned());
    request.create_parents = Some(true);
    {
        let create = service.create_folder("test", &request);
        tokio::pin!(create);
        assert!(futures::poll!(&mut create).is_pending());
        service.probe.wait().await?;
    }
    service.probe.resume.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while service.probe.completed.lock().is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert!(root.join("one").is_dir());
    assert!(!root.join("one/two").exists());
    let history = service.probe.completed.lock();
    assert_eq!(history.len(), 1);
    assert!(matches!(&history[0][..], [Effect::Created {dst,..}] if dst.requested.1 == "/one"));
    Ok(())
}

#[tokio::test]
async fn mutation_scope_panic_finalizes_prior_effects_test() -> TestResult {
    let (_dir, state) = state().await?;
    let service = &state.mutation;
    let cancel = CancellationToken::new();
    let error = service
        .execute::<()>(cancel.clone(), |scope| {
            Box::pin(async move {
                scope.create_folder("test", "/saved", false).await?;
                panic!("injected failure after a commit")
            })
        })
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::TaskError);
    assert!(!cancel.is_cancelled());
    let history = service.probe.completed.lock();
    assert_eq!(history.len(), 1);
    assert!(matches!(&history[0][..], [Effect::Created {dst,..}] if dst.requested.1 == "/saved"));
    Ok(())
}

#[tokio::test]
async fn mutation_scope_distinguishes_created_and_merged_move_destinations_test() -> TestResult {
    let (_dir, state) = state().await?;
    let service = &state.mutation;
    let root = &state.conf.libraries[0].path;
    std::fs::create_dir(root.join("source"))?;
    for (path, moving) in [("/copy", false), ("/moved", true), ("/copy", true)] {
        let source = service.select("test", "/source", true, moving).await?;
        let dst = service.target("test", path).await?.inspect().await?;
        service
            .execute(CancellationToken::new(), move |scope| {
                Box::pin(async move {
                    scope.directory(&source, &dst, moving, ConflictPolicy::Overwrite).await?;
                    Ok(())
                })
            })
            .await?;
    }
    let history = service.probe.completed.lock();
    assert_eq!(history.len(), 3);
    assert!(matches!(&history[0][..], [Effect::Created { for_move: false, .. }]));
    assert!(matches!(&history[1][..], [Effect::Created { for_move: true, .. }]));
    assert!(history[2].is_empty());
    Ok(())
}
