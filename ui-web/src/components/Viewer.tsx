import { useQuery, useQueryClient } from "@tanstack/react-query";
import { t } from "i18next";
import {
    ChevronLeft,
    ChevronRight,
    CircleSlash,
    Download,
    Ellipsis,
    Frame,
    GalleryHorizontal,
    Maximize,
    Minimize,
    Pause,
    Play,
    Square,
    ThumbsDown,
    ThumbsUp,
    Trash2,
    Undo2,
    X,
} from "lucide-react";
import { type PointerEvent, useCallback, useEffect, useRef, useState } from "react";
import { clientTimings } from "../api/clientTimings";
import { imageSource } from "../images/source";
import type { ImageSpec } from "../images/spec";
import { useImageWants } from "../images/wants";
import { type Entry, entryKind } from "../library/entries";
import { canMutate } from "../library/entryActions";
import { type Listing, type ListingSource, useListing } from "../library/listing";
import { toastError } from "../library/notify";
import type { DisplaySet, SortPreference } from "../library/preferences";
import { putRating, RATING_LABELS, type Rating, ratingQuery } from "../library/ratingTags";
import { keepRange, reachablePages, type TimelineSource, useTimelineStore } from "../library/timeline";
import { type BrowseLocation, CROSS_LIBRARY_SCOPE, entryAddress, relativePath, viewKey } from "../location";
import { DisplayImages } from "../viewer/displayImages";
import { useViewerDisplayMode, type ViewerDisplayMode } from "../viewer/displayMode";
import { filmstripItemSide } from "../viewer/filmstrip";
import { createGestureRecognizer, type Gesture, type PointerSample } from "../viewer/gestures";
import { displayImageSpec, fileContentUrl, originalImageUrl } from "../viewer/urls";
import { useFullscreen } from "../viewer/useFullscreen";
import { type SlideshowStep, useSlideshow } from "../viewer/useSlideshow";
import {
    clampPan,
    clampZoom,
    displayRequestSize,
    doubleTapView,
    findEntry,
    fittedWidth,
    type IndexedEntry,
    isViewable,
    loadedNeighbor,
    needsOriginal,
    neighbor,
    type OriginalImageMode,
    type OriginalTiming,
    originalTiming,
    type ViewTransform,
    viewableNear,
    zoomAround,
    zoomView,
} from "../viewer/viewer";
import { DeleteDialog } from "./DeleteDialog";
import { Filmstrip } from "./Filmstrip";
import { GalleryStrip } from "./GalleryStrip";
import { Modal } from "./Modal";
import { PositionMeter } from "./PositionMeter";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "./ui/dropdown-menu";
import { Toaster } from "./ui/sonner";
import { VideoPlayer } from "./VideoPlayer";
import { ViewerSettings, type ViewerSettingsProps } from "./ViewerSettings";

interface ViewerProps {
    /// ビューアの範囲と、前後へ移る基準のフォルダと、開いている Entry。検索では範囲が `CROSS_LIBRARY_SCOPE` で、基準は `/` である。
    location: BrowseLocation;
    /// 前後へ移る一覧の出どころ。
    source: ListingSource;
    /// 一覧の並べ替え。前後の Entry への移動は、グリッドと同じ並び順に従う。
    sort: SortPreference;
    /// 元の画像へ差し替える時機の表示設定。今の画面の幅の区分の組の値を渡す。
    originalImage: OriginalImageMode;
    /// The size level (1 to 5) of the filmstrip in the display set for the current screen width.
    filmstripSize: number;
    /// Writes a change of the display set for the current screen width. The viewer settings panel uses it.
    onDisplaySetChange: (patch: Partial<DisplaySet>) => void;
    /// 狭い画面か。狭い画面にはフィルムストリップとダウンロードと削除のボタンを出さない。
    narrow: boolean;
    /// 開いている Library が読み取り専用か。読み取り専用なら削除できない。
    libraryReadonly: boolean;
    /// 開く Entry の相対パス。`undefined` なら閉じる。同じフォルダの別の Entry へ移るときも使う。
    onChange: (name: string | undefined) => void;
}

/// ビューアの一覧の読み込みを、フィルムストリップの見えている範囲に必要なページとして受け取る。
function useWantedPages() {
    const [wantedPages, setWantedPages] = useState<ReadonlySet<number>>(new Set());
    const changeWantedPages = useCallback(
        (pages: ReadonlySet<number>) =>
            setWantedPages((previous) => ([...previous].join(",") === [...pages].join(",") ? previous : pages)),
        [],
    );
    return { wantedPages, changeWantedPages };
}

/// フォルダの一覧から前後へ移る、画像と動画のビューア。
export function Viewer({ sort, source, ...props }: ViewerProps) {
    const { wantedPages, changeWantedPages } = useWantedPages();
    const listing = useListing(source, sort, wantedPages);
    return (
        <ViewerView
            {...props}
            listing={listing}
            scope={[sort.key, sort.order, JSON.stringify(source)]}
            onPages={changeWantedPages}
        />
    );
}

interface TimelineViewerProps extends Omit<ViewerProps, "location" | "sort" | "source"> {
    /// What the timeline reads.
    source: TimelineSource;
    /// 開く Entry の鍵（先頭の `/` を除く）。Library の id を含む。
    view: string;
}

/// タイムラインの順で前後へ移るビューア。開いたときの Entry を中央に含む範囲から読み、前後へ読み足す。
/// Entry は Library を横断するので、所在はタイムラインの範囲の鍵から求める。
export function TimelineViewer({ source, view, ...props }: TimelineViewerProps) {
    const [opened] = useState(view);
    const store = useTimelineStore(source, { kind: "around", path: viewKey(opened) });
    const { wantedPages, changeWantedPages } = useWantedPages();
    const path = viewKey(view);
    // フィルムストリップを遠くへ送っても、開いている Entry から離れすぎたページは読まない。
    const current = store.locate(path);
    const reachable = reachablePages(current, wantedPages);
    const pagesKey = [...reachable].join(",");
    // biome-ignore lint/correctness/useExhaustiveDependencies: reachable は pagesKey から作り直せる値で、内容の変化だけを gate にする
    useEffect(() => {
        const controller = new AbortController();
        if (reachable.size > 0) void store.loadPages([...reachable], controller.signal).catch(() => {});
        return () => controller.abort();
    }, [pagesKey, store]);
    // 読み直しで範囲が差し替わったときに、今の Entry の近くから読み直せるよう、位置の目印を渡す。
    useEffect(() => {
        store.setFocus(path);
    }, [store, path]);
    // 開いている Entry とフィルムストリップの範囲から遠い Entry を捨てて、長く前後へ移っても保持する量が増え続けないようにする。
    const keep = keepRange(current, reachable);
    // biome-ignore lint/correctness/useExhaustiveDependencies: version は読み込みが終わるたびに保持範囲を確かめ直させる gate である
    useEffect(() => {
        if (keep) store.trim(keep.first, keep.last);
    }, [store, keep?.first, keep?.last, store.version]);
    // 範囲に今の Entry がなければ、その Entry を中央に含む範囲へ読み直す。
    const missing = store.isLoaded && store.locate(path) === undefined;
    useEffect(() => {
        if (missing) store.recenter(path);
    }, [missing, store, path]);
    return (
        <ViewerView
            {...props}
            location={{ libraryId: CROSS_LIBRARY_SCOPE, path: "/", view }}
            listing={store}
            scope={["timeline"]}
            onPages={changeWantedPages}
        />
    );
}

interface ViewerViewProps extends Omit<ViewerProps, "sort" | "source"> {
    listing: Listing;
    /// 一覧の条件。変わったら、開いている Entry の位置を探し直す。
    scope: readonly unknown[];
    /// フィルムストリップの見えている範囲に必要なページ。一覧を読む側へ渡す。
    onPages: (pages: ReadonlySet<number>) => void;
}

/// 画像と動画のビューア。サーバが縮めた表示用画像を出し、表示設定で選んだ時機に元の画像へ差し替える。
function ViewerView({
    location,
    listing,
    scope,
    onPages: changeWantedPages,
    originalImage,
    filmstripSize,
    onDisplaySetChange,
    narrow,
    libraryReadonly,
    onChange,
}: ViewerViewProps) {
    const name = location.view;
    // A narrow screen always uses standard mode, and its visit does not change the saved mode.
    const [savedMode, setSavedMode] = useViewerDisplayMode();
    const mode: ViewerDisplayMode = narrow ? "standard" : savedMode;
    const gallery = mode === "gallery";
    const identity = JSON.stringify([location.libraryId, location.path, ...scope, name, listing.snapshot]);
    const [found, setFound] = useState<{ identity: string; index?: number; done: boolean; error?: string }>({
        identity,
        done: false,
    });
    const [moving, setMoving] = useState(false);
    const [preparingDeletion, setPreparingDeletion] = useState(false);
    const movement = useRef<AbortController | undefined>(undefined);
    // 前後への移動やフィルムストリップで移るときに、もう分かっている移動先。URL が変わった後に探し直す間も
    // 「読み込み中…」を挟まず、フィルムストリップを出したまま移る。位置の Entry が移動先と違えば、使わずに探し直す。
    const [arrival, setArrival] = useState<IndexedEntry>();
    if (found.identity !== identity) {
        const arrived =
            arrival !== undefined &&
            name !== undefined &&
            listing.entryAt(arrival.index)?.path === arrival.entry.path &&
            relativePath(location.path, arrival.entry.path) === name;
        setFound(arrived ? { identity, index: arrival.index, done: true } : { identity, done: false });
        setMoving(false);
        setPreparingDeletion(false);
    }
    const index = found.identity === identity ? found.index : undefined;
    const current = index === undefined ? undefined : listing.entryAt(index);
    const [detailOwner] = useState(() => ({}));
    const currentPath = current?.path;
    useEffect(() => {
        listing.setDetailPriority?.(detailOwner, currentPath ? [currentPath] : []);
        return () => listing.releaseDetailPriority?.(detailOwner);
    }, [listing, detailOwner, currentPath]);
    // フィルムストリップに出す位置。開いている Entry を探し直す間も直前の位置で出し続け、作り直してちらつかないようにする。
    const [stripIndex, setStripIndex] = useState<number>();
    if (index !== undefined && index !== stripIndex) {
        setStripIndex(index);
    }
    /// 位置の分かっている Entry へ移る。
    const moveTo = (target: IndexedEntry) => {
        setArrival(target);
        onChange(relativePath(location.path, target.entry.path));
    };
    const previous = index === undefined ? undefined : loadedNeighbor(listing, index, -1);
    const next = index === undefined ? undefined : loadedNeighbor(listing, index, 1);

    /// URL の相対パスや版が変わったら、古い探索の結果で別の画像へ移らないよう止める。
    useEffect(() => {
        const controller = new AbortController();
        if (name !== undefined) {
            void findEntry(listing, location.path, name, controller.signal)
                .then((entry) => {
                    if (!controller.signal.aborted) setFound({ identity, index: entry?.index, done: true });
                })
                .catch(() => {
                    if (!controller.signal.aborted) setFound({ identity, done: true, error: t("viewer.listFailed") });
                });
        }
        return () => {
            controller.abort();
            movement.current?.abort();
        };
    }, [identity, listing, name, location.path]);

    // フィルムストリップのサムネイルの「欲しい」。一覧のタイルサイズによらず、1 つの位置の幅で切り抜く。
    // The side follows the size level, so changing the level wants the new size with new wants.
    const filmstripSide = filmstripItemSide(filmstripSize);
    const { wants: filmstripWants } = useImageWants(location.libraryId, 1, false, "crop", filmstripSide);

    // 画面の大きさは、開いたときの値で決める。
    const [screen] = useState(() => ({
        width: window.innerWidth,
        height: window.innerHeight,
        pixelRatio: window.devicePixelRatio,
    }));
    /// 表示用画像の要求の大きさ。拡大せずに元の画像へ差し替える画像は、すぐ差し替わるので画素密度を掛けない。
    const sizeOf = useCallback(
        (target: Entry) =>
            displayRequestSize(
                screen.width,
                screen.height,
                originalTiming(target, originalImage) === "immediate" ? 1 : screen.pixelRatio,
            ),
        [screen, originalImage],
    );

    /// 表示中の画像と、読み込み済みの隣の画像の「欲しい」。隣は先に欲しいと言い、移ったときの待ちを減らす。隣が動画なら言わない。
    /// どちらでもなくなった画像は欲しい一覧から外し、daemon がまだ作り始めていなければ作らせない。
    const [displayImages] = useState(() => new DisplayImages(imageSource()));
    useEffect(() => () => displayImages.dispose(), [displayImages]);
    useEffect(() => {
        const kept: ImageSpec[] = [];
        // Gallery mode shows thumbnails, so it wants no display images.
        if (gallery) {
            displayImages.retain(kept);
            return;
        }
        if (current !== undefined && entryKind(current) === "image") {
            kept.push(displayImageSpec(location.libraryId, current.path, sizeOf(current)));
        }
        for (const neighborEntry of [previous, next]) {
            if (
                neighborEntry === undefined ||
                neighborEntry === "unread" ||
                entryKind(neighborEntry.entry) !== "image"
            ) {
                continue;
            }
            const spec = displayImageSpec(location.libraryId, neighborEntry.entry.path, sizeOf(neighborEntry.entry));
            displayImages.prefetch(spec);
            kept.push(spec);
        }
        displayImages.retain(kept);
    }, [gallery, current, previous, next, location.libraryId, sizeOf, displayImages]);

    // スライドショーの自動の移動。停止したときに、読み込み中のものも取り消す。
    const autoMovement = useRef<AbortController | undefined>(undefined);
    /// 前後へ移る。別の移動か、削除の確認の準備の最中は、始めない。中断されても、その移動が最後なら、`moving` を解除する。
    const step = async (direction: -1 | 1, auto = false): Promise<SlideshowStep> => {
        if (index === undefined || moving || preparingDeletion || deletion) return "busy";
        const controller = new AbortController();
        movement.current?.abort();
        movement.current = controller;
        if (auto) autoMovement.current = controller;
        setMoving(true);
        try {
            const entry = await neighbor(listing, index, direction, controller.signal);
            if (controller.signal.aborted) return "busy";
            if (!entry) return "end";
            moveTo(entry);
            return "moved";
        } catch {
            if (controller.signal.aborted) return "busy";
            setFound((value) => ({ ...value, error: t("viewer.nextFailed") }));
            return "end";
        } finally {
            if (movement.current === controller) setMoving(false);
        }
    };
    const stepForward = () => step(1);
    const stepBackward = () => step(-1);
    /// Moves to the image or video at or nearest a position of the position meter, reading its page first.
    const seek = async (target: number) => {
        if (moving || preparingDeletion || deletion) return;
        const controller = new AbortController();
        movement.current?.abort();
        movement.current = controller;
        setMoving(true);
        try {
            const entry = await viewableNear(listing, target, controller.signal);
            if (!controller.signal.aborted && entry) moveTo(entry);
        } catch {
            if (!controller.signal.aborted) setFound((value) => ({ ...value, error: t("viewer.nextFailed") }));
        } finally {
            if (movement.current === controller) setMoving(false);
        }
    };

    // レートモード。入っている間、←・→・↑ は評価と次の Entry への移動に使う。スライドショーとは同時に使わない。
    const client = useQueryClient();
    const [rateMode, setRateMode] = useState(false);
    // 表示用画像が出た（か、読めないと分かった）画像。スライドショーは、これが変わるたびに 5 秒を数え直す。
    const [settledPath, setSettledPath] = useState<string>();
    const slideshow = useSlideshow({
        settled: current !== undefined && settledPath === current.path ? current.path : undefined,
        advance: () => step(1, true),
    });
    const { running: slideshowRunning, start: startSlideshowTimer, stop: stopSlideshowTimer } = slideshow;
    /// スライドショーを止める。次の範囲を読み込み中の自動の移動も取り消し、読み終えても移らないようにする。
    const stopSlideshow = useCallback(() => {
        autoMovement.current?.abort();
        stopSlideshowTimer();
    }, [stopSlideshowTimer]);
    /// スライドショーを始める。削除の確認の準備中と確認中は、始めない。
    const startSlideshow = () => {
        if (preparingDeletion || deletion) return;
        setRateMode(false);
        startSlideshowTimer();
    };
    // 開いている Entry が画像でも動画でもなくなったか、見つからなかったら止める。読み込み中（`current` がない間）は止めない。
    const slideshowUnavailable =
        (current !== undefined && entryKind(current) !== "image" && entryKind(current) !== "video") ||
        (found.done && current === undefined);
    useEffect(() => {
        if (slideshowRunning && slideshowUnavailable) stopSlideshow();
    }, [slideshowRunning, slideshowUnavailable, stopSlideshow]);

    /// スライドショー中の動画が最後まで再生されたか、再生できないと分かったら、次へ進む。次がなければ止まる。
    const videoDone = () => {
        if (!slideshowRunning) return;
        void step(1, true).then((result) => {
            if (result === "end") stopSlideshow();
        });
    };

    // 外枠の要素は、全画面にする要素と、メニューを描く先に使う。`dialog` の要素は全画面にできない。
    const [outer, setOuter] = useState<HTMLElement | null>(null);
    const fullscreen = useFullscreen(outer);
    const isImage = current !== undefined && entryKind(current) === "image";
    /// スライドショーの操作を出すか。画像のほか、スライドショーが動画に差し掛かっている間も出す。
    const showsSlideshow = isImage || (slideshowRunning && current !== undefined && entryKind(current) === "video");
    // 削除の確認。移動先は、確認を出す前に今の一覧で決める。削除の後は一覧が読み直されて位置がずれるので、位置でなく相対パスで持つ。
    // `destination` がなければ、削除の後にビューアを閉じる。
    const [deletion, setDeletion] = useState<{ path: string; destination: string | undefined }>();
    if (narrow && deletion) {
        setDeletion(undefined);
    }
    // 狭い画面の「その他」のメニュー。画面が広くなったり、画像でなくなったりしたら、閉じたものとして扱う。
    const [menuOpen, setMenuOpen] = useState(false);
    const menuVisible = menuOpen && narrow && showsSlideshow;
    // 外枠の中の確認のダイアログやメニューが開いている間は、ビューアのキー操作を行わない。それぞれの Esc と矢印キーに任せる。
    // The viewer settings panel is a popover drawn inside the outer frame. It is closed whenever the gear is not shown.
    const [settingsOpen, setSettingsOpen] = useState(false);
    const isVideo = current !== undefined && entryKind(current) === "video";
    const settingsShowsFilmstrip = !narrow && mode === "standard" && (isImage || isVideo);
    const settingsShowsOriginalImage = isImage && !gallery;
    const settingsVisible = settingsOpen && (settingsShowsFilmstrip || settingsShowsOriginalImage);
    const nestedOpen = menuVisible || settingsVisible || deletion !== undefined;
    /// 閉じる操作。全画面の間は全画面だけを終え、ビューアを開いたままにする。
    const requestClose = () => {
        if (nestedOpen) return;
        if (fullscreen.active) void fullscreen.exit();
        else onChange(undefined);
    };

    /// 削除の確認を出す。スライドショーを止め、次の画像、なければ前の画像を、削除の後の移動先にする。
    const requestDeletion = async () => {
        if (index === undefined || current === undefined || moving || preparingDeletion || deletion) return;
        stopSlideshow();
        const controller = new AbortController();
        movement.current = controller;
        setPreparingDeletion(true);
        try {
            const target =
                (await neighbor(listing, index, 1, controller.signal)) ??
                (await neighbor(listing, index, -1, controller.signal));
            if (controller.signal.aborted) return;
            // 準備の間に始められたスライドショーがあっても、確認を出す時点で止める。
            stopSlideshow();
            setDeletion({
                path: current.path,
                destination: target === undefined ? undefined : relativePath(location.path, target.entry.path),
            });
        } catch {
            if (!controller.signal.aborted) setFound((value) => ({ ...value, error: t("viewer.nextFailed") }));
        } finally {
            if (movement.current === controller) setPreparingDeletion(false);
        }
    };

    const ratable = current !== undefined && isViewable(current);
    const rating = useQuery({ ...ratingQuery(location.libraryId, current?.path ?? ""), enabled: rateMode && ratable });
    // Entry ごとの評価の記録の順番。同じ Entry へは前の記録を終えてから次を送り、取り消しが先の記録を追い越さないようにする。
    const ratingWrites = useRef(new Map<string, Promise<void>>());
    const writeRating = (path: string, task: () => Promise<void>, failure: string) => {
        const write = (ratingWrites.current.get(path) ?? Promise.resolve()).then(task);
        const settled = write.catch(() => {});
        ratingWrites.current.set(path, settled);
        void settled.then(() => {
            if (ratingWrites.current.get(path) === settled) ratingWrites.current.delete(path);
        });
        void write.catch(() => toastError(failure, { toasterId: VIEWER_TOASTER }));
    };
    // 評価の操作の履歴。ビューアを開いている間だけ持ち、取り消すと新しいものから戻す。
    // 記録する前の評価は、キャッシュになければ読んでから記録する。
    const [rateHistory, setRateHistory] = useState<{ target: IndexedEntry; previous: Promise<Rating> }[]>([]);
    /// 評価を記録し、次の Entry へ移る。記録は移動を待たせず、失敗したらトーストで知らせる。
    const rate = (value: Rating) => {
        if (index === undefined || current === undefined || !ratable) return;
        const query = ratingQuery(location.libraryId, current.path);
        const cached = client.getQueryData<Rating>(query.queryKey);
        const previous = cached === undefined ? client.fetchQuery(query) : Promise.resolve(cached);
        const path = current.path;
        setRateHistory((history) => [...history, { target: { index, entry: current }, previous }]);
        writeRating(
            path,
            async () => {
                // 前の評価を読めなくても記録はする。その操作は取り消せない。
                await previous.catch(() => {});
                await putRating(client, location.libraryId, path, value);
            },
            t("viewer.saveRatingFailed"),
        );
        void step(1);
    };
    /// 最後の評価の操作を取り消す。その Entry へ戻り、評価を記録する前の値へ書き戻す。
    const undoRating = () => {
        const last = rateHistory.at(-1);
        if (last === undefined || preparingDeletion || deletion) return;
        setRateHistory((history) => history.slice(0, -1));
        const path = last.target.entry.path;
        writeRating(
            path,
            async () => {
                await putRating(client, location.libraryId, path, await last.previous);
            },
            t("viewer.undoRatingFailed"),
        );
        movement.current?.abort();
        if (last.target.entry.path !== current?.path) moveTo(last.target);
    };
    const toggleRateMode = () => {
        if (!rateMode) stopSlideshow();
        setRateMode(!rateMode);
    };
    /// Changes the display mode. Gallery mode has neither the slideshow nor rate mode, so entering it stops them.
    const changeMode = (next: ViewerDisplayMode) => {
        if (next === "gallery") {
            stopSlideshow();
            setRateMode(false);
        }
        setSavedMode(next);
    };

    // キー操作は、フォーカスがどこにあっても効くよう、window で受ける。無効にしたボタンでフォーカスを失っても、効き続ける。
    // ブラウザの戻る操作のショートカットなど、修飾キーつきの操作は奪わない。
    useEffect(() => {
        const keyDown = (event: KeyboardEvent) => {
            // Radix の確認のダイアログとメニューは、Esc を処理すると `preventDefault` する。
            if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || nestedOpen) {
                return;
            }
            // 動画のプレーヤーにフォーカスがあるときの矢印キーは、シークと音量の操作に任せる。
            if (event.key.startsWith("Arrow") && event.target instanceof HTMLMediaElement) {
                return;
            }
            if (event.key === "Escape") {
                event.preventDefault();
                requestClose();
            } else if (event.key === "r" && !narrow && ratable) {
                event.preventDefault();
                // Rate mode needs one image at a time, so gallery mode gives way to focus mode.
                if (gallery) changeMode("focus");
                toggleRateMode();
            } else if (rateMode && ratable && event.key === "ArrowUp") {
                event.preventDefault();
                undoRating();
            } else if (rateMode && ratable && event.key in RATE_KEYS) {
                event.preventDefault();
                rate(RATE_KEYS[event.key as keyof typeof RATE_KEYS]);
            } else if (event.key === "ArrowLeft" && current && isViewable(current)) {
                event.preventDefault();
                void stepBackward();
            } else if (event.key === "ArrowRight" && current && isViewable(current)) {
                event.preventDefault();
                void stepForward();
            }
        };
        window.addEventListener("keydown", keyDown);
        return () => window.removeEventListener("keydown", keyDown);
    });

    // Keeps the bottom part and the gallery while the open Entry is searched for again, so they are not rebuilt.
    const stripShown = !narrow && stripIndex !== undefined && (current === undefined || isViewable(current));
    const galleryShown = gallery && stripShown && (current !== undefined || !found.done);

    return (
        <Modal label={name} onClose={requestClose} outerRef={setOuter}>
            <div className="flex items-center justify-between px-4 py-2 text-sm">
                <span className="flex min-w-0 items-center gap-2">
                    <span className="truncate">{name}</span>
                    {rateMode && ratable && <RatingBadge rating={rating.data} />}
                </span>
                <HeaderActions
                    displayMode={!narrow ? { mode, onChange: changeMode } : undefined}
                    rate={!narrow && !gallery && ratable ? { active: rateMode, toggle: toggleRateMode } : undefined}
                    image={showsSlideshow}
                    slideshowAvailable={!gallery}
                    narrow={narrow}
                    slideshow={{ running: slideshow.running, start: startSlideshow, stop: stopSlideshow }}
                    fullscreen={fullscreen}
                    download={
                        current && isImage
                            ? { href: fileContentUrl(location.libraryId, current.path), name: current.name }
                            : undefined
                    }
                    deletable={
                        current !== undefined &&
                        canMutate({ readonly: libraryReadonly }, current) &&
                        !moving &&
                        !preparingDeletion
                    }
                    onDelete={() => void requestDeletion()}
                    menuOpen={menuVisible}
                    onMenuOpenChange={setMenuOpen}
                    settings={{
                        filmstrip: settingsShowsFilmstrip,
                        originalImage: settingsShowsOriginalImage,
                        set: { filmstripSize, originalImage },
                        onChange: onDisplaySetChange,
                        open: settingsVisible,
                        onOpenChange: setSettingsOpen,
                    }}
                    container={outer}
                    onClose={() => onChange(undefined)}
                />
            </div>
            <div className="relative min-h-0 flex-1">
                {galleryShown && stripIndex !== undefined ? (
                    <GalleryStrip
                        listing={listing}
                        libraryId={location.libraryId}
                        index={stripIndex}
                        side={Math.max(screen.width, screen.height)}
                        onSelect={moveTo}
                        onFocus={(target) => {
                            changeMode("focus");
                            if (target.entry.path !== current?.path) moveTo(target);
                        }}
                        onPages={changeWantedPages}
                    />
                ) : (
                    <div className={mode === "focus" ? "absolute inset-x-[10%] inset-y-6" : "absolute inset-0"}>
                        {current === undefined ? (
                            <p className="p-6 text-neutral-300">
                                {found.error ?? (found.done && !deletion ? t("viewer.notFound") : t("common.loading"))}
                            </p>
                        ) : entryKind(current) === "video" ? (
                            <VideoPlayer
                                key={current.path}
                                libraryId={location.libraryId}
                                path={current.path}
                                onDone={videoDone}
                            />
                        ) : entryKind(current) !== "image" ? (
                            <p className="p-6 text-neutral-300">{t("viewer.unsupported")}</p>
                        ) : (
                            <ViewerImage
                                key={current.path}
                                images={displayImages}
                                libraryId={location.libraryId}
                                entry={current}
                                size={sizeOf(current)}
                                timing={originalTiming(current, originalImage)}
                                onSettled={() => setSettledPath(current.path)}
                                onFlick={(direction) => {
                                    if (!nestedOpen) void step(direction);
                                }}
                                onSwipeDown={requestClose}
                            />
                        )}
                    </div>
                )}
                {current && found.error && (
                    <p role="alert" className="absolute bottom-2 left-2 text-sm text-neutral-300">
                        {found.error}
                    </p>
                )}
                {moving && (
                    <p role="status" className="absolute bottom-2 right-2 text-sm text-neutral-300">
                        {t("common.loading")}
                    </p>
                )}
                {current && isViewable(current) ? (
                    <>
                        <button
                            type="button"
                            aria-label={t("viewer.previous")}
                            disabled={previous === undefined || moving}
                            className="absolute left-2 top-1/2 -translate-y-1/2 rounded-full bg-white/10 p-2 hover:bg-white/20 disabled:opacity-20 max-md:p-2.5"
                            onClick={stepBackward}
                        >
                            <ChevronLeft className="size-6" />
                        </button>
                        <button
                            type="button"
                            aria-label={t("viewer.next")}
                            disabled={next === undefined || moving}
                            className="absolute right-2 top-1/2 -translate-y-1/2 rounded-full bg-white/10 p-2 hover:bg-white/20 disabled:opacity-20 max-md:p-2.5"
                            onClick={stepForward}
                        >
                            <ChevronRight className="size-6" />
                        </button>
                    </>
                ) : null}
                {rateMode && ratable && (
                    <RatingPad
                        canUndo={rateHistory.length > 0}
                        onRate={rate}
                        onUndo={undoRating}
                        video={current !== undefined && entryKind(current) === "video"}
                    />
                )}
            </div>
            <DeleteDialog
                target={
                    deletion
                        ? { libraryId: location.libraryId, items: new Map([[deletion.path, { folder: false }]]) }
                        : undefined
                }
                container={outer}
                // 失敗のときはビューアが開いたままなので、ビューアの中に出す。成功してビューアを閉じるときは、閉じた後も見えるよう、ルートの `Toaster` に出す。
                toasters={{
                    failure: VIEWER_TOASTER,
                    success: deletion?.destination === undefined ? undefined : VIEWER_TOASTER,
                }}
                onClose={() => setDeletion(undefined)}
                onDeleted={() => onChange(deletion?.destination)}
            />
            <Toaster id={VIEWER_TOASTER} position="top-center" />
            {stripShown &&
                (mode === "standard" ? (
                    <Filmstrip
                        listing={listing}
                        index={stripIndex}
                        side={filmstripSide}
                        wants={filmstripWants}
                        onSelect={moveTo}
                        onPages={changeWantedPages}
                    />
                ) : (
                    <PositionMeter
                        first={listing.loadedFrom ?? 0}
                        count={(listing.totalCount ?? 0) - (listing.loadedFrom ?? 0)}
                        index={stripIndex}
                        onSeek={(target) => void seek(target)}
                    />
                ))}
        </Modal>
    );
}

/// ビューアが開いている間の結果のトーストを描く `Toaster` の `id`。外枠の要素の中に置き、モーダルと全画面の上に見せる。
const VIEWER_TOASTER = "viewer";

/// レートモードのキーと、記録する評価。↑ は元に戻す操作に使う。
const RATE_KEYS = { ArrowLeft: "bad", ArrowRight: "good", ArrowDown: "none" } as const satisfies Record<string, Rating>;

interface RatingPadProps {
    canUndo: boolean;
    onRate: (rating: Rating) => void;
    onUndo: () => void;
    /// 動画のコントロールに重ならないよう、上へずらすか。
    video: boolean;
}

/// レートモードの間、表示の領域の右下に、矢印キーと同じ十字の形で評価のボタンを出す。
function RatingPad({ canUndo, onRate, onUndo, video }: RatingPadProps) {
    const buttonClass =
        "flex size-10 items-center justify-center rounded-full bg-black/50 text-white hover:bg-black/70 disabled:opacity-30";
    return (
        <fieldset
            aria-label={t("common.rating")}
            className={`absolute right-4 grid grid-cols-3 grid-rows-3 gap-1 ${video ? "bottom-20" : "bottom-4"}`}
        >
            <button
                type="button"
                aria-label={t("viewer.undo")}
                title={t("viewer.undoTitle")}
                disabled={!canUndo}
                className={`${buttonClass} col-start-2 row-start-1`}
                onClick={onUndo}
            >
                <Undo2 className="size-5" />
            </button>
            <button
                type="button"
                aria-label={t("rating.bad")}
                title={t("viewer.badTitle")}
                className={`${buttonClass} col-start-1 row-start-2`}
                onClick={() => onRate("bad")}
            >
                <ThumbsDown className="size-5" />
            </button>
            <button
                type="button"
                aria-label={t("rating.good")}
                title={t("viewer.goodTitle")}
                className={`${buttonClass} col-start-3 row-start-2`}
                onClick={() => onRate("good")}
            >
                <ThumbsUp className="size-5" />
            </button>
            <button
                type="button"
                aria-label={t("rating.none")}
                title={t("viewer.noneTitle")}
                className={`${buttonClass} col-start-2 row-start-3`}
                onClick={() => onRate("none")}
            >
                <CircleSlash className="size-5" />
            </button>
        </fieldset>
    );
}

/// レートモードで、開いている Entry の評価を出す。未評価のときは操作の案内を出す。
function RatingBadge({ rating }: { rating: Rating | undefined }) {
    if (rating === "good" || rating === "bad") {
        const Icon = rating === "good" ? ThumbsUp : ThumbsDown;
        return (
            <span
                data-rating={rating}
                className="flex shrink-0 items-center gap-1 rounded bg-white/15 px-1.5 py-0.5 text-xs"
            >
                <Icon className="size-3" />
                {RATING_LABELS[rating]}
            </span>
        );
    }
    return (
        <span data-rating="none" className="shrink-0 text-xs text-neutral-300">
            {t("viewer.rateHint")}
        </span>
    );
}

interface HeaderActionsProps {
    /// The switch of display modes. Only a wide screen has it.
    displayMode: { mode: ViewerDisplayMode; onChange: (mode: ViewerDisplayMode) => void } | undefined;
    /// レートモードの入口。広い画面の画像と動画にだけ置く。
    rate: { active: boolean; toggle: () => void } | undefined;
    /// 開いている Entry が画像か。スライドショーと全画面表示は、画像のビューアにだけ置く。
    image: boolean;
    /// Whether the slideshow button is shown. Gallery mode has no slideshow.
    slideshowAvailable: boolean;
    narrow: boolean;
    slideshow: { running: boolean; start: () => void; stop: () => void };
    fullscreen: { supported: boolean; active: boolean; toggle: () => Promise<void> };
    /// 開いている画像の元のファイル。広い画面の画像にだけ出す。
    download: { href: string; name: string } | undefined;
    /// 開いている画像を削除できるか。
    deletable: boolean;
    onDelete: () => void;
    menuOpen: boolean;
    onMenuOpenChange: (open: boolean) => void;
    /// The viewer settings panel, without the container. The gear is hidden when neither setting applies.
    settings: Omit<ViewerSettingsProps, "container">;
    /// メニューを描く先。モーダルの外枠の要素。
    container: HTMLElement | null;
    onClose: () => void;
}

/// ビューアのヘッダーの操作。広い画面はボタンを並べ、狭い画面は「その他」のメニューにまとめる。
function HeaderActions({
    displayMode,
    rate,
    image,
    slideshowAvailable,
    narrow,
    slideshow,
    fullscreen,
    download,
    deletable,
    onDelete,
    menuOpen,
    onMenuOpenChange,
    settings,
    container,
    onClose,
}: HeaderActionsProps) {
    const slideshowLabel = slideshow.running ? t("viewer.stopSlideshow") : t("viewer.slideshow");
    const fullscreenLabel = fullscreen.active ? t("viewer.exitFullscreen") : t("viewer.fullscreen");
    const toggleSlideshow = slideshow.running ? slideshow.stop : slideshow.start;
    const buttonClass = "inline-flex items-center justify-center rounded p-1.5 hover:bg-white/10 max-md:size-11";
    return (
        <div className="flex items-center gap-1">
            {displayMode && <DisplayModeSwitch {...displayMode} />}
            {rate && (
                <button
                    type="button"
                    aria-label={t("viewer.rateMode")}
                    aria-pressed={rate.active}
                    title={rate.active ? t("viewer.exitRateMode") : t("viewer.enterRateMode")}
                    className={`${buttonClass} ${rate.active ? "bg-white/20" : ""}`}
                    onClick={rate.toggle}
                >
                    <ThumbsUp className="size-4" />
                </button>
            )}
            {narrow && <ViewerSettings {...settings} container={container} />}
            {image && narrow && (
                <DropdownMenu open={menuOpen} onOpenChange={onMenuOpenChange}>
                    <DropdownMenuTrigger asChild>
                        <button
                            type="button"
                            aria-label={t("viewer.more")}
                            title={t("viewer.more")}
                            className={buttonClass}
                        >
                            <Ellipsis className="size-4" />
                        </button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end" container={container}>
                        <DropdownMenuItem onSelect={toggleSlideshow}>{slideshowLabel}</DropdownMenuItem>
                        {fullscreen.supported && (
                            <DropdownMenuItem onSelect={() => void fullscreen.toggle()}>
                                {fullscreenLabel}
                            </DropdownMenuItem>
                        )}
                    </DropdownMenuContent>
                </DropdownMenu>
            )}
            {image && !narrow && (
                <>
                    {slideshowAvailable && (
                        <button
                            type="button"
                            aria-label={slideshowLabel}
                            title={slideshowLabel}
                            className={buttonClass}
                            onClick={toggleSlideshow}
                        >
                            {slideshow.running ? <Pause className="size-4" /> : <Play className="size-4" />}
                        </button>
                    )}
                    {fullscreen.supported && (
                        <button
                            type="button"
                            aria-label={fullscreenLabel}
                            title={fullscreenLabel}
                            className={buttonClass}
                            onClick={() => void fullscreen.toggle()}
                        >
                            {fullscreen.active ? <Minimize className="size-4" /> : <Maximize className="size-4" />}
                        </button>
                    )}
                    {download && (
                        <a
                            aria-label={t("common.download")}
                            title={t("common.download")}
                            href={download.href}
                            download={download.name}
                            className={buttonClass}
                        >
                            <Download className="size-4" />
                        </a>
                    )}
                    <button
                        type="button"
                        aria-label={t("common.delete")}
                        title={t("common.delete")}
                        disabled={!deletable}
                        className={`${buttonClass} disabled:opacity-40`}
                        onClick={onDelete}
                    >
                        <Trash2 className="size-4" />
                    </button>
                </>
            )}
            {!narrow && <ViewerSettings {...settings} container={container} />}
            <button type="button" aria-label={t("common.close")} className={buttonClass} onClick={onClose}>
                <X className="size-4" />
            </button>
        </div>
    );
}

/// The switch of three choices between the viewer's display modes, in the header of a wide screen.
function DisplayModeSwitch({
    mode,
    onChange,
}: {
    mode: ViewerDisplayMode;
    onChange: (mode: ViewerDisplayMode) => void;
}) {
    const items = [
        { mode: "standard", label: t("viewer.modeStandard"), icon: <Square className="size-3.5" /> },
        { mode: "gallery", label: t("viewer.modeGallery"), icon: <GalleryHorizontal className="size-3.5" /> },
        { mode: "focus", label: t("viewer.modeFocus"), icon: <Frame className="size-3.5" /> },
    ] as const;
    return (
        // biome-ignore lint/a11y/useSemanticElements: fieldset has a legend and a browser frame that the header does not want
        <div
            role="group"
            aria-label={t("viewer.displayMode")}
            className="mr-1 flex items-center rounded-md border border-white/20 p-0.5"
        >
            {items.map((item) => (
                <button
                    key={item.mode}
                    type="button"
                    aria-pressed={item.mode === mode}
                    className={`flex items-center gap-1 rounded px-2 py-1 text-xs hover:bg-white/10 ${item.mode === mode ? "bg-white/20" : ""}`}
                    onClick={() => onChange(item.mode)}
                >
                    {item.icon}
                    {item.label}
                </button>
            ))}
        </div>
    );
}

interface ViewerImageProps {
    images: DisplayImages;
    libraryId: string;
    entry: Entry;
    size: { width: number; height: number };
    timing: OriginalTiming;
    /// 表示用画像が出たか、読めないと分かったときに呼ぶ。
    onSettled: () => void;
    /// A flick at the whole view asks for the next (1) or previous (-1) image, as the arrow keys do.
    onFlick: (direction: -1 | 1) => void;
    /// A downward swipe at the whole view asks to close the viewer, as the close button does.
    onSwipeDown: () => void;
}

/// 1 枚の画像と、その拡大と移動。Entry が変わると作り直し、拡大と元の画像の状態を捨てる。
function ViewerImage({ images, libraryId, entry, size, timing, onSettled, onFlick, onSwipeDown }: ViewerImageProps) {
    // Entry ごとに作り直すので、作った時刻が、この Entry へ移った時刻になる。
    const [shownFrom] = useState(() => performance.now());
    // 元の画像を要求し始めた時刻。
    const originalFrom = useRef(0);
    // 画像を出す領域の要素と大きさ。ウィンドウの大きさが変わっても追う。
    const [stage, setStage] = useState<HTMLDivElement | null>(null);
    const [container, setContainer] = useState({ width: 0, height: 0 });
    const [{ zoom, pan }, setView] = useState<ViewTransform>({ zoom: 1, pan: { x: 0, y: 0 } });
    const [natural, setNatural] = useState<{ width: number; height: number } | undefined>(undefined);
    const [originalReady, setOriginalReady] = useState(false);
    const [originalFailed, setOriginalFailed] = useState(false);
    const [displayFailed, setDisplayFailed] = useState(false);
    const drag = useRef<{ x: number; y: number } | undefined>(undefined);
    const [recognizer] = useState(createGestureRecognizer);
    const settle = useRef(onSettled);
    settle.current = onSettled;

    // 表示用画像を interactive で欲しいと言う。先読みを読み終えていれば、それを使う。
    const { width, height } = size;
    const [displaySource, setDisplaySource] = useState<string | undefined>(undefined);
    useEffect(() => {
        let active = true;
        images.show(displayImageSpec(libraryId, entry.path, { width, height })).then(
            (source) => {
                if (active) setDisplaySource(source);
            },
            () => {
                if (active) {
                    setDisplayFailed(true);
                    settle.current();
                }
            },
        );
        return () => {
            active = false;
        };
    }, [images, libraryId, entry.path, width, height]);

    useEffect(() => {
        if (!stage) {
            return;
        }
        const observer = new ResizeObserver(([observed]) =>
            setContainer({ width: observed?.contentRect.width ?? 0, height: observed?.contentRect.height ?? 0 }),
        );
        observer.observe(stage);
        return () => observer.disconnect();
    }, [stage]);

    // ホイールで拡大する。ページのスクロールに奪われないよう、passive にしない。
    useEffect(() => {
        if (!stage) {
            return;
        }
        const wheel = (event: WheelEvent) => {
            event.preventDefault();
            setView((current) => zoomView(current, event.deltaY, container));
        };
        stage.addEventListener("wheel", wheel, { passive: false });
        return () => stage.removeEventListener("wheel", wheel);
    }, [stage, container]);

    const zoomedBeyondDisplay =
        natural !== undefined &&
        needsOriginal({
            fittedWidth: fittedWidth(container, natural),
            zoom,
            pixelRatio: window.devicePixelRatio,
            naturalWidth: natural.width,
        });
    // 一度要求した元の画像は、縮小しても外さない。読み込み中の要素を作り直して、読み込み前の画像を見せることがないようにする。
    const [originalRequested, setOriginalRequested] = useState(false);
    if (timing === "onZoom" && zoomedBeyondDisplay && !originalRequested) {
        setOriginalRequested(true);
    }
    // 直後に差し替える画像は、表示用画像が出てから要求する。
    const wantsOriginal =
        !originalFailed && (timing === "immediate" ? natural !== undefined : timing === "onZoom" && originalRequested);
    if (wantsOriginal && originalFrom.current === 0) {
        originalFrom.current = performance.now();
    }

    // A mouse drags an enlarged image. Touch and pen go through the gesture recognizer.
    const sampleOf = (event: PointerEvent): PointerSample => ({
        id: event.pointerId,
        time: event.timeStamp,
        x: event.clientX,
        y: event.clientY,
    });
    /// A client position as a position from the center of the stage, where the image is scaled from.
    const fromCenter = (point: { x: number; y: number }) => {
        const rect = stage?.getBoundingClientRect();
        return {
            x: point.x - (rect?.left ?? 0) - container.width / 2,
            y: point.y - (rect?.top ?? 0) - container.height / 2,
        };
    };
    const apply = (gesture: Gesture | undefined) => {
        switch (gesture?.kind) {
            case "flickLeft":
                onFlick(1);
                break;
            case "flickRight":
                onFlick(-1);
                break;
            case "swipeDown":
                onSwipeDown();
                break;
            case "doubleTap": {
                const point = fromCenter(gesture.point);
                setView((current) => doubleTapView(current, point, container));
                break;
            }
            case "pinch": {
                const { scale, shift } = gesture;
                // Scale around where the midpoint was, then move by how far it went, so the content under the fingers stays under them.
                const midpoint = fromCenter({ x: gesture.midpoint.x - shift.x, y: gesture.midpoint.y - shift.y });
                setView((current) => zoomAround(current, scale, midpoint, container, shift));
                break;
            }
            case "pan": {
                const { x, y } = gesture.delta;
                setView((current) => ({
                    zoom: current.zoom,
                    pan: clampPan({ x: current.pan.x + x, y: current.pan.y + y }, current.zoom, container),
                }));
                break;
            }
        }
    };
    const pointerDown = (event: PointerEvent) => {
        if (event.pointerType !== "mouse") {
            event.currentTarget.setPointerCapture(event.pointerId);
            recognizer.down(sampleOf(event));
        } else if (zoom > 1) {
            drag.current = { x: event.clientX - pan.x, y: event.clientY - pan.y };
            event.currentTarget.setPointerCapture(event.pointerId);
        }
    };
    const pointerMove = (event: PointerEvent) => {
        if (event.pointerType !== "mouse") {
            apply(recognizer.move(sampleOf(event), zoom));
            return;
        }
        const origin = drag.current;
        if (origin) {
            const x = event.clientX - origin.x;
            const y = event.clientY - origin.y;
            setView((current) => ({ zoom: current.zoom, pan: clampPan({ x, y }, current.zoom, container) }));
        }
    };
    const pointerUp = (event: PointerEvent) => {
        if (event.pointerType !== "mouse") {
            apply(recognizer.up(sampleOf(event), zoom));
        } else {
            drag.current = undefined;
        }
    };
    const pointerCancel = (event: PointerEvent) => {
        if (event.pointerType !== "mouse") {
            recognizer.cancel(event.pointerId);
        } else {
            drag.current = undefined;
        }
    };

    if (displayFailed) {
        return <p className="p-6 text-neutral-300">{t("viewer.imageFailed")}</p>;
    }

    return (
        <div
            ref={setStage}
            // The stage takes every touch gesture itself, so the browser neither scrolls the page nor pulls to refresh from it.
            className={`absolute inset-0 touch-none overscroll-contain overflow-hidden select-none ${zoom > 1 ? "cursor-grab" : ""}`}
            onPointerDown={pointerDown}
            onPointerMove={pointerMove}
            onPointerUp={pointerUp}
            onPointerCancel={pointerCancel}
        >
            <div
                className="absolute inset-0"
                style={{ transform: `translate(${pan.x}px, ${pan.y}px) scale(${clampZoom(zoom)})` }}
            >
                {displaySource !== undefined && (
                    <img
                        src={displaySource}
                        alt={entry.name}
                        draggable={false}
                        className="absolute inset-0 h-full w-full object-contain"
                        onLoad={(event) => {
                            // 画像は WebSocket で届くので、Resource Timing の内訳はない。欲しいと言ってから出るまでを測る。
                            const durationMs = Math.round((performance.now() - shownFrom) * 10) / 10;
                            clientTimings.record({
                                ...entryAddress(libraryId, entry.path),
                                operation: "display_image",
                                durationMs,
                            });
                            clientTimings.record({
                                ...entryAddress(libraryId, entry.path),
                                operation: "viewer_display",
                                durationMs,
                            });
                            setNatural({
                                width: event.currentTarget.naturalWidth,
                                height: event.currentTarget.naturalHeight,
                            });
                            onSettled();
                        }}
                        onError={() => {
                            setDisplayFailed(true);
                            onSettled();
                        }}
                    />
                )}
                {wantsOriginal && (
                    // ブラウザが表示できない形式なら、差し替えずに表示用画像のまま拡大する。読み込み中は見せない。
                    <img
                        src={originalImageUrl(libraryId, entry.path)}
                        alt=""
                        aria-hidden="true"
                        draggable={false}
                        data-original=""
                        className={`absolute inset-0 h-full w-full object-contain ${originalReady ? "" : "invisible"}`}
                        onLoad={(event) => {
                            clientTimings.recordResource(
                                "original_image",
                                event.currentTarget.currentSrc,
                                libraryId,
                                entry.path,
                                originalFrom.current,
                            );
                            setOriginalReady(true);
                        }}
                        onError={() => setOriginalFailed(true)}
                    />
                )}
            </div>
        </div>
    );
}
