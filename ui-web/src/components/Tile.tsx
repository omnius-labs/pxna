import { t } from "i18next";
import { Play } from "lucide-react";
import { type KeyboardEvent, type MouseEvent, useState, useSyncExternalStore } from "react";
import type { ImageWants } from "../images/wants";
import { isCut, useClipboard } from "../library/clipboard";
import { type Entry, entryKind } from "../library/entries";
import { PLACE_HEIGHT } from "../library/grid";
import type { DisplaySet } from "../library/preferences";
import { useFlipbook } from "../thumbnails/useFlipbook";
import { EntryIcon } from "./EntryIcon";
import { SelectionCheck } from "./SelectionCheck";

interface TileProps {
    entry: Entry;
    place?: string;
    wants: ImageWants;
    libraryId: string;
    thumbnailSize: number;
    /// タイルの表示の一辺（CSS ピクセル）。
    tileSide: number;
    shape: DisplaySet["thumbnailShape"];
    index: number;
    selected: boolean;
    focusable: boolean;
    onClick: (event: MouseEvent, index: number) => void;
    onDoubleClick: () => void;
    onKeyDown: (event: KeyboardEvent, index: number) => void;
}

export function Tile({
    entry,
    place,
    wants,
    libraryId,
    thumbnailSize: size,
    tileSide,
    shape,
    index,
    selected,
    focusable,
    onClick,
    onDoubleClick,
    onKeyDown,
}: TileProps) {
    const clipboard = useClipboard();
    const cut = isCut(clipboard.contents, libraryId, entry.path);
    const kind = entryKind(entry);
    const thumbnail = useSyncExternalStore(wants.subscribe, () => wants.getState(entry.path));
    // 動画のタイルにマウスを重ねている間は、スプライトシートのフレームを順に切り替える。
    const [hovering, setHovering] = useState(false);
    const flipbook = useFlipbook(hovering && kind === "video", libraryId, entry.path, size, shape, tileSide);
    return (
        <div
            role="option"
            aria-selected={selected}
            data-index={index}
            data-kind={kind}
            tabIndex={focusable ? 0 : -1}
            title={entry.name}
            // A selected tile has a frame in `primary`, and the focus ring is drawn outside it with a gap, so that a focused selected tile shows both (Web UI Design §3.2, §3.3).
            className={`flex flex-col rounded outline-none focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-ring focus-visible:outline-solid ${selected ? "bg-accent text-accent-foreground ring-2 ring-primary" : ""}`}
            style={{ width: tileSide, opacity: cut ? 0.4 : undefined }}
            onClick={(event) => onClick(event, index)}
            onDoubleClick={onDoubleClick}
            onKeyDown={(event) => onKeyDown(event, index)}
        >
            {/* biome-ignore lint/a11y/noStaticElementInteractions: ホバーの入れ子状態の管理で、キーボード操作は外側の role="option" の要素で担う */}
            <div
                className="relative flex items-center justify-center overflow-hidden rounded bg-muted text-muted-foreground"
                style={{ width: tileSide, height: tileSide }}
                onMouseEnter={() => setHovering(true)}
                onMouseLeave={() => setHovering(false)}
            >
                {flipbook ? (
                    <div className="h-full w-full" style={flipbook} data-flipbook="" />
                ) : thumbnail.status === "ready" ? (
                    <img
                        src={thumbnail.url}
                        alt=""
                        draggable={false}
                        className={`h-full w-full ${shape === "fit" ? "object-contain" : "object-cover"}`}
                    />
                ) : (
                    <EntryIcon kind={kind} className="h-16 w-16" />
                )}
                {selected && <SelectionCheck className="top-1.5 left-1.5" />}
                {kind === "video" && (
                    <span
                        role="img"
                        aria-label={t("tile.video")}
                        className="absolute bottom-1 right-1 flex items-center rounded bg-black/60 px-1 h-4 text-white"
                    >
                        <Play aria-hidden="true" className="size-2.5 fill-current" />
                    </span>
                )}
            </div>
            <span className="truncate px-1 pt-1 text-center text-xs">{entry.name}</span>
            {cut && <span className="sr-only">{t("common.cutState")}</span>}
            {place !== undefined && (
                <span
                    title={place}
                    className="truncate px-1 text-center text-xs leading-5 text-muted-foreground"
                    style={{ height: PLACE_HEIGHT }}
                >
                    {place}
                </span>
            )}
        </div>
    );
}
