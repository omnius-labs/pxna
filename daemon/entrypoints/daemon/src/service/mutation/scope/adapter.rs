use super::*;

impl LibraryMutationService {
    /// 変更の終わりに、一覧のスナップショットを捨て、タイムラインへ変更した Entry を知らせ、なくなった Entry の評価とタグとフォルダの設定を消す。
    ///
    /// タイムラインは、もう存在しない Entry の行を消し終えてから戻る。
    pub(crate) async fn apply_changes(&self, invalidation: &ListingInvalidation) {
        self.storage.invalidate_browse_caches();
        self.snapshots.invalidate(invalidation).await;
        let entries = invalidation.entries();
        self.timeline.changed(&entries).await;
        self.forget_missing(&entries).await;
    }

    /// 変更した Entry のうち、ファイルシステムからなくなったものの評価とタグとフォルダの設定を消す。フォルダと archive のときは、配下の行も消える。Shelf の location は残す。
    ///
    /// 移動は先に `renamed`、`moved_across`、`folder_left` が行を付け替えているので、移動元の path に移すべきものは残っていない。
    /// ファイルの操作は済んでいるので、消すのに失敗しても操作は失敗にしない。
    async fn forget_missing(&self, entries: &std::collections::HashMap<String, Vec<String>>) {
        for (id, paths) in entries {
            let Ok(library) = self.library(id, false) else {
                continue;
            };
            for path in paths {
                let local = library.path.join(path.trim_start_matches('/'));
                let gone = matches!(tokio::fs::symlink_metadata(&local).await, Err(error) if error.kind() == io::ErrorKind::NotFound);
                if !gone {
                    continue;
                }
                if let Err(error) = self.rating_tags.forget(id, path).await {
                    warn!(library = id, path, ?error, "rating tags: cannot forget a removed entry");
                }
                if let Err(error) = self.shelves.forget(id, path).await {
                    warn!(library = id, path, ?error, "shelves: cannot forget the settings of a removed folder");
                }
            }
        }
    }

    /// 同じ Library の中の名前の変更と移動を、タイムラインの行の付け替えで反映する。名前の索引も、タイムラインが同じ排他の中で付け替える。
    ///
    /// ファイルの操作は済んでいるので、反映に失敗しても操作は失敗にせず、次の集計に任せる。
    pub(crate) async fn renamed(&self, id: &str, src: &str, dst: &str) {
        if let Err(error) = self.timeline.renamed(id, src, dst).await {
            warn!(library = id, src, dst, ?error, "timeline: cannot apply rename");
        }
        self.moved_across(id, src, id, dst).await;
    }

    /// 移動した Entry の評価とタグ、フォルダの設定、Shelf の location を、移動先の path へ付け替える。Library をまたぐ移動にも使う。
    ///
    /// ファイルの操作は済んでいるので、付け替えに失敗しても操作は失敗にしない。
    async fn moved_across(&self, src_library: &str, src: &str, dst_library: &str, dst: &str) {
        if let Err(error) = self.rating_tags.moved(src_library, src, dst_library, dst).await {
            warn!(src_library, src, dst_library, dst, ?error, "rating tags: cannot carry marks to the destination");
        }
        if let Err(error) = self.shelves.moved(src_library, src, dst_library, dst).await {
            warn!(
                src_library,
                src,
                dst_library,
                dst,
                ?error,
                "shelves: cannot carry settings and locations to the destination"
            );
        }
    }

    /// Settings from a previous occupant do not apply to a newly created folder.
    ///
    /// As with the other reassignments, a failure does not fail the operation.
    async fn folder_created(&self, library: &str, path: &str) {
        if let Err(error) = self.shelves.forget(library, path).await {
            warn!(library, path, ?error, "shelves: cannot clear the settings at a created folder");
        }
    }

    /// A move that goes entry by entry removed the folder `src` after moving all of it into `dst`, so what names the folder itself follows.
    ///
    /// As with the other reassignments, a failure does not fail the operation.
    async fn folder_left(&self, src_library: &str, src: &str, dst_library: &str, dst: &str) {
        if let Err(error) = self.shelves.moved_folder(src_library, src, dst_library, dst).await {
            warn!(
                src_library,
                src,
                dst_library,
                dst,
                ?error,
                "shelves: cannot carry a folder's settings and locations to the destination"
            );
        }
    }
}

use super::endpoint::Endpoint;
use omnius_pxna_engine::model::FsEntryKind;

#[derive(Debug, Clone)]
pub(super) enum Effect {
    Published {
        dst: Endpoint,
        replaced: Option<FsEntryKind>,
    },
    Created {
        dst: Endpoint,
        for_move: bool,
    },
    Removed {
        src: Endpoint,
        kind: FsEntryKind,
    },
    Moved {
        src: Endpoint,
        dst: Endpoint,
        kind: FsEntryKind,
        replaced: Option<FsEntryKind>,
    },
    FolderLeft {
        src: Endpoint,
        dst: Endpoint,
        merged: bool,
    },
}

/// Transitional adapter. The scope owns the confirmed facts until completion.
#[derive(Default)]
pub(super) struct Reactions {
    pub(super) effects: Vec<Effect>,
}

impl Reactions {
    fn include(changes: &mut ListingInvalidation, endpoint: &Endpoint) {
        for (id, path) in &endpoint.views {
            if let Err(error) = changes.include_entry(id, path) {
                warn!(id, path, physical = ?endpoint.physical, ?error, "cannot invalidate a library path");
            }
        }
    }

    pub(super) async fn complete(self, service: &LibraryMutationService) {
        if self.effects.is_empty() {
            return;
        }
        let mut changes = ListingInvalidation::default();
        for effect in self.effects {
            match effect {
                Effect::Published { dst, replaced } => {
                    trace!(?replaced, path = ?dst.physical, "published file");
                    Self::include(&mut changes, &dst);
                }
                Effect::Created { dst, for_move } => {
                    Self::include(&mut changes, &dst);
                    // Preserve the existing move-only cleanup until Shelf observes changes directly.
                    if for_move {
                        service.folder_created(&dst.requested.0, &dst.requested.1).await;
                    }
                }
                Effect::Removed { src, kind } => {
                    trace!(?kind, path = ?src.physical, "removed entry");
                    Self::include(&mut changes, &src);
                }
                Effect::Moved { src, dst, kind, replaced } => {
                    trace!(?kind, ?replaced, "moved entry");
                    Self::include(&mut changes, &src);
                    Self::include(&mut changes, &dst);
                    let (from, old) = src.requested;
                    let (to, new) = dst.requested;
                    if from == to {
                        service.renamed(&from, &old, &new).await;
                    } else {
                        service.moved_across(&from, &old, &to, &new).await;
                    }
                }
                Effect::FolderLeft { src, dst, merged } => {
                    trace!(merged, "moved folder after its children");
                    Self::include(&mut changes, &src);
                    Self::include(&mut changes, &dst);
                    service.folder_left(&src.requested.0, &src.requested.1, &dst.requested.0, &dst.requested.1).await;
                }
            }
        }
        service.apply_changes(&changes).await;
    }
}
