import { useQuery } from "@tanstack/react-query";
import { t } from "i18next";
import { ChevronDown, ChevronUp, SlidersHorizontal } from "lucide-react";
import { type ReactNode, type RefObject, useEffect, useRef, useState } from "react";

import { ENTRY_KIND_LABELS } from "../library/entries";
import { librariesQuery } from "../library/queries";
import { tagVocabularyQuery } from "../library/ratingTags";
import { narrowingConditionCount } from "../library/shelves";
import { isTypingTarget } from "../library/shortcuts";
import { useDebouncedParam } from "../library/useDebouncedParam";
import {
    ENTRY_KIND_NAMES,
    type EntryKindName,
    parseRatingFilter,
    type ShelfLocation,
    type UnsavedShelfLocation,
} from "../location";
import { Tree } from "./Tree";
import { Button } from "./ui/button";
import { Checkbox } from "./ui/checkbox";
import { Input } from "./ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "./ui/popover";
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from "./ui/sheet";

/// The conditions of a Shelf as the bar edits them. The viewer's Entry and the Layout are not conditions and are left as they are.
type Conditions = UnsavedShelfLocation;

interface ConditionsProps {
    conditions: Conditions;
    /// Called with the changed conditions. The bar does not know whether the Shelf is saved.
    onChange: (next: Conditions) => void;
    /// The timeline Layout is chosen, which lists images and videos only, so no other kind is offered.
    timeline?: boolean;
}

const ratingOptions = () =>
    [
        { value: "", label: t("shelf.all") },
        { value: "good", label: t("rating.good") },
        { value: "bad", label: t("rating.bad") },
        { value: "none", label: t("rating.none") },
    ] as const;

function sameLocation(a: ShelfLocation, b: ShelfLocation): boolean {
    return a.libraryId === b.libraryId && a.path === b.path;
}

/// The label of a location: the Library name followed by the Library-relative path.
function locationLabel(location: ShelfLocation, names: ReadonlyMap<string, string>): string {
    return `${names.get(location.libraryId) ?? location.libraryId}${location.path === "/" ? "" : location.path}`;
}

function useLibraryNames(): Map<string, string> {
    const libraries = useQuery(librariesQuery);
    return new Map((libraries.data ?? []).map((library) => [library.id, library.name]));
}

/// The text of the folded row: the conditions in effect, in the order of the bar.
export function conditionsSummary(conditions: Conditions, names: ReadonlyMap<string, string>): string {
    const locations = conditions.locations ?? [];
    const parts = [
        locations.length === 0
            ? t("shelf.everyLibrary")
            : locations.length === 1 && locations[0] !== undefined
              ? locationLabel(locations[0], names)
              : t("shelf.locationsCount", { count: locations.length }),
    ];
    if (conditions.flat) parts.push(t("shelf.noSubfolders"));
    if (conditions.archives) parts.push(t("shelf.insideArchives"));
    if (conditions.query) parts.push(`“${conditions.query}”`);
    if (conditions.rating !== undefined) parts.push(t(`rating.${conditions.rating}`));
    for (const tag of conditions.tags) parts.push(`#${tag}`);
    if (conditions.kinds !== undefined) parts.push(conditions.kinds.map((kind) => ENTRY_KIND_LABELS[kind]).join(", "));
    return parts.join(" · ");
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

/// The locations, chosen in a popover with the tree of every Library. No checked location means the root of every Library.
function LocationsPicker({ conditions, onChange }: ConditionsProps) {
    const names = useLibraryNames();
    const locations = conditions.locations ?? [];
    const change = (next: ShelfLocation[]) =>
        onChange({ ...conditions, locations: next.length === 0 ? undefined : next });
    return (
        <Popover>
            <PopoverTrigger asChild>
                <Button
                    variant="outline"
                    size="sm"
                    className="max-w-64 justify-between"
                    aria-label={t("shelf.chooseLocations")}
                >
                    <span className="min-w-0 truncate">
                        {locations.length === 0
                            ? t("shelf.everyLibrary")
                            : locations.length === 1 && locations[0] !== undefined
                              ? locationLabel(locations[0], names)
                              : t("shelf.locationsCount", { count: locations.length })}
                    </span>
                    <ChevronDown />
                </Button>
            </PopoverTrigger>
            <PopoverContent align="start" className="flex w-80 flex-col gap-2 p-2">
                <Button
                    variant="ghost"
                    size="sm"
                    className="justify-start"
                    disabled={locations.length === 0}
                    onClick={() => change([])}
                >
                    {t("shelf.clearLocations")}
                </Button>
                <div className="h-72 overflow-hidden rounded border">
                    <Tree
                        checks={{
                            isChecked: (libraryId, path) =>
                                locations.some((location) => sameLocation(location, { libraryId, path })),
                            onToggle: (libraryId, path, checked) =>
                                change(
                                    checked
                                        ? [...locations, { libraryId, path }]
                                        : locations.filter((location) => !sameLocation(location, { libraryId, path })),
                                ),
                        }}
                    />
                </div>
            </PopoverContent>
        </Popover>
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

/// The conditions other than the name terms, in the order of the bar.
function OtherConditions({ conditions, onChange, idPrefix }: ConditionsProps & { idPrefix: string }) {
    return (
        <>
            <LocationsPicker conditions={conditions} onChange={onChange} />
            <CheckField
                id={`${idPrefix}-flat`}
                label={t("shelf.noSubfolders")}
                checked={!!conditions.flat}
                onCheckedChange={(checked) => onChange({ ...conditions, flat: checked || undefined })}
            />
            <CheckField
                id={`${idPrefix}-archives`}
                label={t("shelf.insideArchives")}
                checked={!!conditions.archives}
                onCheckedChange={(checked) => onChange({ ...conditions, archives: checked || undefined })}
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

/// The conditions bar above a Shelf's listing on a wide screen. It folds into one row that names the conditions in effect.
/// `/` pressed outside input fields and dialogs unfolds it and focuses the name terms.
/// The save controls of the open Shelf, shown at the end of the bar and of the narrow sheet: "保存" and "元に戻す", or "Shelf として保存".
type SaveControls = { actions?: ReactNode };

export function ShelfConditionsBar({
    conditions,
    onChange,
    defaultOpen,
    actions,
    timeline,
}: ConditionsProps & SaveControls & { defaultOpen: boolean }) {
    const [open, setOpen] = useState(defaultOpen);
    const names = useLibraryNames();
    const input = useRef<HTMLInputElement>(null);
    const [focusPending, setFocusPending] = useState(defaultOpen);
    // The same bar stays while the URL of an Unsaved Shelf changes, so opening one with no conditions, as the create button does,
    // unfolds it again. Correct it while drawing, because correcting it in an effect redraws twice.
    const [seenDefaultOpen, setSeenDefaultOpen] = useState(defaultOpen);
    if (defaultOpen !== seenDefaultOpen) {
        setSeenDefaultOpen(defaultOpen);
        if (defaultOpen) {
            setOpen(true);
            setFocusPending(true);
        }
    }
    useEffect(() => {
        if (open && focusPending) {
            input.current?.focus();
            setFocusPending(false);
        }
    }, [open, focusPending]);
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
            setOpen(true);
            setFocusPending(true);
            input.current?.focus();
        };
        window.addEventListener("keydown", keyDown);
        return () => window.removeEventListener("keydown", keyDown);
    }, []);

    if (!open) {
        return (
            <section
                aria-label={t("shelf.conditions")}
                className="flex shrink-0 items-center gap-2 border-b px-3 py-1.5"
            >
                <p className="min-w-0 flex-1 truncate text-muted-foreground">{conditionsSummary(conditions, names)}</p>
                {actions}
                <Button variant="ghost" size="sm" onClick={() => setOpen(true)} aria-expanded={false}>
                    {t("shelf.edit")}
                    <ChevronDown />
                </Button>
            </section>
        );
    }
    return (
        <section
            aria-label={t("shelf.conditions")}
            className="flex shrink-0 flex-wrap items-center gap-x-4 gap-y-2 border-b px-3 py-2"
        >
            <OtherConditions conditions={conditions} onChange={onChange} idPrefix="shelf-bar" />
            <div className="w-56">
                <TermsField conditions={conditions} onChange={onChange} input={input} />
            </div>
            <FilterConditions conditions={conditions} onChange={onChange} idPrefix="shelf-bar" timeline={timeline} />
            <div className="ml-auto flex items-center gap-2">{actions}</div>
            <Button
                variant="ghost"
                size="sm"
                onClick={() => setOpen(false)}
                aria-expanded={true}
                aria-label={t("shelf.fold")}
            >
                <ChevronUp />
            </Button>
        </section>
    );
}

/// The row a narrow screen shows below the header: the name terms, and a button that opens the other conditions in a sheet and shows how many of them narrow the listing.
export function ShelfConditionsRow({ conditions, onChange, actions, timeline }: ConditionsProps & SaveControls) {
    const [open, setOpen] = useState(false);
    const count = narrowingConditionCount(conditions);
    return (
        <div className="flex items-center gap-2">
            <div className="min-w-0 flex-1">
                <TermsField conditions={conditions} onChange={onChange} />
            </div>
            <Button
                variant="outline"
                size="icon"
                className="relative shrink-0"
                aria-label={count > 0 ? t("shelf.conditionsCount", { count }) : t("shelf.conditions")}
                onClick={() => setOpen(true)}
            >
                <SlidersHorizontal />
                {count > 0 && (
                    <span
                        aria-hidden="true"
                        className="absolute -right-1 -top-1 flex size-4 items-center justify-center rounded-full bg-primary text-[10px] text-primary-foreground"
                    >
                        {count}
                    </span>
                )}
            </Button>
            <Sheet open={open} onOpenChange={setOpen}>
                <SheetContent side="bottom" className="max-h-[80dvh] overflow-y-auto">
                    <SheetHeader className="border-b">
                        <SheetTitle>{t("shelf.conditions")}</SheetTitle>
                        <SheetDescription className="sr-only">{t("shelf.conditionsDescription")}</SheetDescription>
                    </SheetHeader>
                    <div className="flex flex-col gap-4 p-4">
                        <OtherConditions conditions={conditions} onChange={onChange} idPrefix="shelf-sheet" />
                        <FilterConditions
                            conditions={conditions}
                            onChange={onChange}
                            idPrefix="shelf-sheet"
                            timeline={timeline}
                        />
                        {actions !== undefined && (
                            <div className="flex items-center gap-2 border-t pt-4">{actions}</div>
                        )}
                    </div>
                </SheetContent>
            </Sheet>
        </div>
    );
}
