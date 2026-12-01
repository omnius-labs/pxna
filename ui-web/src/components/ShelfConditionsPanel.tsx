import { useQuery } from "@tanstack/react-query";
import { t } from "i18next";
import { ChevronDown, ChevronRight, X } from "lucide-react";
import { type ReactNode, type RefObject, useEffect, useRef, useState } from "react";

import { CONDITIONS_HEIGHT, CONDITIONS_HEIGHT_KEY, useConditionsFolded } from "../library/conditionsPanel";
import { ENTRY_KIND_LABELS } from "../library/entries";
import { usePanelWidth } from "../library/panelWidth";
import { librariesQuery } from "../library/queries";
import { tagVocabularyQuery } from "../library/ratingTags";
import type { ShelfType } from "../library/shelves";
import { isTypingTarget } from "../library/shortcuts";
import { useDebouncedParam } from "../library/useDebouncedParam";
import {
    ENTRY_KIND_NAMES,
    type EntryKindName,
    parseRatingFilter,
    type ShelfStart,
    type UnsavedShelfLocation,
} from "../location";
import { ResizeHandle } from "./ResizeHandle";
import { Tree } from "./Tree";
import { Button } from "./ui/button";
import { Checkbox } from "./ui/checkbox";
import { Input } from "./ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "./ui/popover";
import { RadioGroup, RadioGroupItem } from "./ui/radio-group";

/// The conditions of a Shelf as the panel edits them. The viewer's Entry and the Layout are not conditions and are left as they are.
type Conditions = UnsavedShelfLocation;

interface ConditionsProps {
    conditions: Conditions;
    /// Called with the changed conditions. The panel does not know whether the Shelf is saved.
    onChange: (next: Conditions) => void;
    /// The Shelf is a timeline Shelf, which lists images and videos only, so no other kind is offered.
    timeline?: boolean;
}

/// The Shelf type the panel shows and changes. Changing it keeps the other conditions as they are, except the kinds of a timeline Shelf.
interface TypeProps {
    type: ShelfType;
    onTypeChange: (type: ShelfType) => void;
}

const ratingOptions = () =>
    [
        { value: "", label: t("shelf.all") },
        { value: "good", label: t("rating.good") },
        { value: "bad", label: t("rating.bad") },
        { value: "none", label: t("rating.none") },
    ] as const;

function sameStart(a: ShelfStart, b: ShelfStart): boolean {
    return a.libraryId === b.libraryId && a.path === b.path;
}

/// The label of a start: the Library name followed by the Library-relative path.
function startLabel(start: ShelfStart, names: ReadonlyMap<string, string>): string {
    return `${names.get(start.libraryId) ?? start.libraryId}${start.path === "/" ? "" : start.path}`;
}

function useLibraryNames(): Map<string, string> {
    const libraries = useQuery(librariesQuery);
    return new Map((libraries.data ?? []).map((library) => [library.id, library.name]));
}

/// The field of name terms. Terms go into the conditions when input stops for 300 ms.
function TermsField({ conditions, onChange, input }: ConditionsProps & { input?: RefObject<HTMLInputElement | null> }) {
    const [draft, setDraft] = useDebouncedParam(conditions.query, (value) =>
        onChange({ ...conditions, query: value === "" ? undefined : value }),
    );
    return (
        <Input
            ref={input}
            type="search"
            aria-label={t("shelf.query")}
            placeholder={t("shelf.placeholder")}
            className="h-8 min-w-0"
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
        />
    );
}

/// A list of places of Libraries, each with × that removes it, and "追加…" (Add…), which opens a popover with the tree of every Library
/// where each folder and archive has a checkbox, so that places can be in several Libraries.
function PlaceList({
    label,
    empty,
    places,
    onChange,
    names,
}: {
    label: string;
    /// What the list shows while it has no place.
    empty: string;
    places: readonly ShelfStart[];
    onChange: (next: ShelfStart[]) => void;
    names: ReadonlyMap<string, string>;
}) {
    return (
        <fieldset aria-label={label} className="flex flex-col gap-1">
            <legend className="sr-only">{label}</legend>
            <div className="flex items-center justify-between">
                <span className="text-xs text-muted-foreground">{label}</span>
                <Popover>
                    <PopoverTrigger asChild>
                        <Button
                            variant="outline"
                            size="sm"
                            className="h-6 px-2 text-xs"
                            aria-label={`${label}: ${t("shelf.add")}`}
                        >
                            {t("shelf.add")}
                        </Button>
                    </PopoverTrigger>
                    <PopoverContent align="start" className="flex w-[min(20rem,calc(100vw-2rem))] flex-col gap-2 p-2">
                        <div className="h-72 overflow-hidden rounded border">
                            <Tree
                                checks={{
                                    isChecked: (libraryId, path) =>
                                        places.some((place) => sameStart(place, { libraryId, path })),
                                    onToggle: (libraryId, path, checked) =>
                                        onChange(
                                            checked
                                                ? [...places, { libraryId, path }]
                                                : places.filter((place) => !sameStart(place, { libraryId, path })),
                                        ),
                                }}
                            />
                        </div>
                    </PopoverContent>
                </Popover>
            </div>
            {places.length === 0 ? (
                <p className="text-muted-foreground">{empty}</p>
            ) : (
                <ul className="flex flex-col">
                    {places.map((place) => (
                        <li key={`${place.libraryId}:${place.path}`} className="flex items-center gap-1">
                            <span className="min-w-0 flex-1 truncate" title={startLabel(place, names)}>
                                {startLabel(place, names)}
                            </span>
                            <Button
                                variant="ghost"
                                size="icon"
                                className="size-6 shrink-0"
                                aria-label={t("shelf.remove", { place: startLabel(place, names) })}
                                onClick={() => onChange(places.filter((candidate) => !sameStart(candidate, place)))}
                            >
                                <X />
                            </Button>
                        </li>
                    ))}
                </ul>
            )}
        </fieldset>
    );
}

/// The Shelf type, "通常" (Normal) or "タイムライン" (Timeline).
function TypeField({ type, onTypeChange, idPrefix }: TypeProps & { idPrefix: string }) {
    return (
        <RadioGroup
            aria-label={t("shelf.type")}
            value={type}
            onValueChange={(value) => onTypeChange(value === "timeline" ? "timeline" : "normal")}
            className="flex flex-wrap items-center gap-x-3 gap-y-1"
        >
            <span className="text-xs text-muted-foreground">{t("shelf.type")}</span>
            {(["normal", "timeline"] as const).map((candidate) => (
                <label
                    key={candidate}
                    htmlFor={`${idPrefix}-type-${candidate}`}
                    className="flex cursor-pointer items-center gap-1 whitespace-nowrap"
                >
                    <RadioGroupItem id={`${idPrefix}-type-${candidate}`} value={candidate} />
                    {t(`shelf.type_${candidate}`)}
                </label>
            ))}
        </RadioGroup>
    );
}

function CheckField({
    id,
    label,
    checked,
    disabled,
    onCheckedChange,
}: {
    id: string;
    label: string;
    checked: boolean;
    disabled?: boolean;
    onCheckedChange: (checked: boolean) => void;
}) {
    return (
        <div className="flex items-center gap-2">
            <Checkbox
                id={id}
                checked={checked}
                disabled={disabled}
                onCheckedChange={(next) => onCheckedChange(next === true)}
            />
            <label htmlFor={id} className="cursor-pointer whitespace-nowrap">
                {label}
            </label>
        </div>
    );
}

function RatingField({ conditions, onChange, name }: ConditionsProps & { name: string }) {
    return (
        <div role="radiogroup" aria-label={t("common.rating")} className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <span className="text-xs text-muted-foreground">{t("common.rating")}</span>
            {ratingOptions().map((rating) => (
                <label key={rating.value} className="flex cursor-pointer items-center gap-1 whitespace-nowrap">
                    <input
                        type="radio"
                        name={name}
                        checked={(conditions.rating ?? "") === rating.value}
                        onChange={() => onChange({ ...conditions, rating: parseRatingFilter(rating.value) })}
                    />
                    {rating.label}
                </label>
            ))}
        </div>
    );
}

function TagsField({ conditions, onChange, idPrefix }: ConditionsProps & { idPrefix: string }) {
    const vocabulary = useQuery(tagVocabularyQuery);
    const words = [...new Set([...(vocabulary.data ?? []), ...conditions.tags])];
    const toggle = (word: string, checked: boolean) =>
        onChange({
            ...conditions,
            tags: checked ? [...conditions.tags, word] : conditions.tags.filter((tag) => tag !== word),
        });
    return (
        <fieldset aria-label={t("common.tags")} className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <legend className="sr-only">{t("common.tags")}</legend>
            <span className="text-xs text-muted-foreground">{t("common.tags")}</span>
            {words.length === 0 ? (
                <span className="text-muted-foreground">{t("shelf.noTags")}</span>
            ) : (
                words.map((word) => (
                    <CheckField
                        key={word}
                        id={`${idPrefix}-tag-${word}`}
                        label={word}
                        checked={conditions.tags.includes(word)}
                        onCheckedChange={(checked) => toggle(word, checked)}
                    />
                ))
            )}
        </fieldset>
    );
}

function KindsField({ conditions, onChange, idPrefix, timeline }: ConditionsProps & { idPrefix: string }) {
    const kinds = conditions.kinds ?? [];
    const toggle = (kind: EntryKindName, checked: boolean) => {
        const next = ENTRY_KIND_NAMES.filter((candidate) => (candidate === kind ? checked : kinds.includes(candidate)));
        onChange({ ...conditions, kinds: next.length === 0 ? undefined : next });
    };
    return (
        <fieldset aria-label={t("shelf.kinds")} className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <legend className="sr-only">{t("shelf.kinds")}</legend>
            <span className="text-xs text-muted-foreground">{t("shelf.kinds")}</span>
            {ENTRY_KIND_NAMES.map((kind) => (
                <CheckField
                    key={kind}
                    id={`${idPrefix}-kind-${kind}`}
                    label={ENTRY_KIND_LABELS[kind]}
                    checked={kinds.includes(kind)}
                    disabled={timeline && kind !== "image" && kind !== "video"}
                    onCheckedChange={(checked) => toggle(kind, checked)}
                />
            ))}
        </fieldset>
    );
}

/// The starts, "Include subfolders", "Also look inside archives", and the ignore list. The Unsaved Shelf's `flat` is the opposite of including subfolders.
function OtherConditions({ conditions, onChange, idPrefix }: ConditionsProps & { idPrefix: string }) {
    const names = useLibraryNames();
    return (
        <>
            <PlaceList
                label={t("shelf.starts")}
                empty={t("shelf.everyLibrary")}
                places={conditions.starts ?? []}
                names={names}
                onChange={(next) => onChange({ ...conditions, starts: next.length === 0 ? undefined : next })}
            />
            <CheckField
                id={`${idPrefix}-flat`}
                label={t("shelf.includeSubfolders")}
                checked={!conditions.flat}
                onCheckedChange={(checked) => onChange({ ...conditions, flat: checked ? undefined : true })}
            />
            <CheckField
                id={`${idPrefix}-archives`}
                label={t("shelf.insideArchives")}
                checked={!!conditions.archives}
                onCheckedChange={(checked) => onChange({ ...conditions, archives: checked || undefined })}
            />
            <PlaceList
                label={t("shelf.ignoreList")}
                empty={t("shelf.ignoreEmpty")}
                places={conditions.excludes ?? []}
                names={names}
                onChange={(next) => onChange({ ...conditions, excludes: next.length === 0 ? undefined : next })}
            />
        </>
    );
}

function FilterConditions({ conditions, onChange, idPrefix, timeline }: ConditionsProps & { idPrefix: string }) {
    return (
        <>
            <RatingField conditions={conditions} onChange={onChange} name={`${idPrefix}-rating`} />
            <TagsField conditions={conditions} onChange={onChange} idPrefix={idPrefix} />
            <KindsField conditions={conditions} onChange={onChange} idPrefix={idPrefix} timeline={timeline} />
        </>
    );
}

/// The save controls of the open Shelf, shown at the end of the panel: "保存" and "元に戻す", or "Shelf として保存".
type SaveControls = { actions?: ReactNode };

/// The conditions panel at the bottom of the Shelf tab, below the list of Shelves, and at the bottom of the narrow drawer.
/// A handle on its top edge changes the height, by dragging or with the up and down arrow keys, and the heading folds it.
/// The height and whether it is folded are saved per device.
/// `/` pressed outside input fields and dialogs unfolds it and focuses the name terms.
export function ShelfConditionsPanel({
    conditions,
    onChange,
    type,
    onTypeChange,
    unfold,
    actions,
}: ConditionsProps & TypeProps & SaveControls & { unfold: boolean }) {
    const timeline = type === "timeline";
    const height = usePanelWidth(CONDITIONS_HEIGHT_KEY, CONDITIONS_HEIGHT);
    const { folded, set: setFolded, unfoldNow } = useConditionsFolded(unfold);
    const input = useRef<HTMLInputElement>(null);
    const [focusPending, setFocusPending] = useState(unfold);
    // `unfold` turns on when an Unsaved Shelf with no conditions is opened while the same panel stays, as the create button does.
    // Correct it while drawing, because correcting it in an effect redraws twice.
    const [seenUnfold, setSeenUnfold] = useState(unfold);
    if (unfold !== seenUnfold) {
        setSeenUnfold(unfold);
        if (unfold) {
            setFocusPending(true);
            if (folded) unfoldNow();
        }
    }
    useEffect(() => {
        if (!folded && focusPending) {
            input.current?.focus();
            setFocusPending(false);
        }
    }, [folded, focusPending]);
    useEffect(() => {
        const keyDown = (event: KeyboardEvent) => {
            if (
                event.key !== "/" ||
                event.altKey ||
                event.ctrlKey ||
                event.metaKey ||
                isTypingTarget(event.target) ||
                document.querySelector('[role="dialog"], [role="alertdialog"]')
            )
                return;
            event.preventDefault();
            setFolded(false);
            setFocusPending(true);
            input.current?.focus();
        };
        window.addEventListener("keydown", keyDown);
        return () => window.removeEventListener("keydown", keyDown);
    }, [setFolded]);

    return (
        <section aria-label={t("shelf.conditions")} className="flex max-h-[60dvh] shrink-0 flex-col border-t">
            {!folded && (
                <ResizeHandle
                    label={t("shelf.conditionsHeight")}
                    range={CONDITIONS_HEIGHT}
                    width={height.width}
                    orientation="horizontal"
                    grows="up"
                    onResize={height.resize}
                    onCommit={height.commit}
                />
            )}
            <h2 className="text-xs font-semibold text-muted-foreground">
                <button
                    type="button"
                    aria-expanded={!folded}
                    className="flex w-full items-center gap-1 px-3 py-1 text-left outline-none hover:bg-sidebar-accent focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring"
                    onClick={() => setFolded(!folded)}
                >
                    {folded ? <ChevronRight className="size-3.5" /> : <ChevronDown className="size-3.5" />}
                    {t("shelf.conditions")}
                </button>
            </h2>
            {!folded && (
                <div className="flex min-h-0 flex-col gap-3 overflow-y-auto px-3 pb-3" style={{ height: height.width }}>
                    <TypeField type={type} onTypeChange={onTypeChange} idPrefix="shelf-panel" />
                    <OtherConditions conditions={conditions} onChange={onChange} idPrefix="shelf-panel" />
                    <TermsField conditions={conditions} onChange={onChange} input={input} />
                    <FilterConditions
                        conditions={conditions}
                        onChange={onChange}
                        idPrefix="shelf-panel"
                        timeline={timeline}
                    />
                    {actions !== undefined && <div className="flex items-center gap-2 border-t pt-3">{actions}</div>}
                </div>
            )}
        </section>
    );
}
