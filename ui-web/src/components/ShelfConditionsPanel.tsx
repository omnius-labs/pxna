import { useQuery } from "@tanstack/react-query";
import { t } from "i18next";
import { ChevronDown, ChevronRight, X } from "lucide-react";
import { type ReactNode, type RefObject, useState } from "react";
import { isComposing } from "../library/composition";
import { CONDITIONS_HEIGHT, CONDITIONS_HEIGHT_KEY, useConditionsFolded } from "../library/conditionsPanel";
import { ENTRY_KIND_LABELS } from "../library/entries";
import { usePanelWidth } from "../library/panelWidth";
import { librariesQuery } from "../library/queries";
import { tagVocabularyQuery } from "../library/ratingTags";
import type { ShelfType } from "../library/shelves";
import { useDebouncedParam } from "../library/useDebouncedParam";
import {
    ENTRY_KIND_NAMES,
    type EntryKindName,
    parseRatingFilter,
    type ShelfConditions,
    type ShelfLocation,
} from "../location";
import { ResizeHandle } from "./ResizeHandle";
import { Tree } from "./Tree";
import { Button } from "./ui/button";
import { Checkbox } from "./ui/checkbox";
import { Input } from "./ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "./ui/popover";
import { RadioGroup, RadioGroupItem } from "./ui/radio-group";

/// The conditions of a Shelf as the panel edits them. The search bar edits its own conditions with the same fields.
type Conditions = ShelfConditions;

export interface ConditionsProps {
    conditions: Conditions;
    /// Called with the changed conditions. The fields do not know what holds them.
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

/// The field of name terms. Terms go into the conditions when input stops for 300 ms.
export function TermsField({
    value,
    onChange,
    input,
    label = t("shelf.query"),
}: {
    value?: string;
    onChange: (value: string | undefined) => void;
    input?: RefObject<HTMLInputElement | null>;
    label?: string;
}) {
    const [draft, setDraft] = useDebouncedParam(value, (next) => onChange(next === "" ? undefined : next));
    return (
        <Input
            ref={input}
            type="search"
            aria-label={label}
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
    places: readonly ShelfLocation[];
    onChange: (next: ShelfLocation[]) => void;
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
                                        places.some((place) => sameLocation(place, { libraryId, path })),
                                    onToggle: (libraryId, path, checked) =>
                                        onChange(
                                            checked
                                                ? [...places, { libraryId, path }]
                                                : places.filter((place) => !sameLocation(place, { libraryId, path })),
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
                            <span className="min-w-0 flex-1 truncate" title={locationLabel(place, names)}>
                                {locationLabel(place, names)}
                            </span>
                            <Button
                                variant="ghost"
                                size="icon"
                                className="size-6 shrink-0"
                                aria-label={t("shelf.remove", { place: locationLabel(place, names) })}
                                onClick={() => onChange(places.filter((candidate) => !sameLocation(candidate, place)))}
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

/// A field of choices puts its label on a line of its own and wraps its choices below it, as the locations and the exclusion patterns do,
/// so that a narrow panel never breaks a line between the label and the first choice or leaves a choice beside the next field's label.
const FIELD = "flex flex-col gap-1";
const FIELD_LABEL = "text-xs text-muted-foreground";
const FIELD_OPTIONS = "flex flex-wrap items-center gap-x-3 gap-y-1";
/// A bare field is the content of a popover whose button names it, so it shows no label and puts one choice on each line.
const BARE_OPTIONS = "flex flex-col gap-1.5";

/// How a field of choices is laid out. `bare` leaves the label to the button that opens it; the field keeps its accessible name.
interface FieldLayout {
    bare?: boolean;
}

export function CheckField({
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
            <label
                htmlFor={id}
                className={
                    disabled ? "cursor-not-allowed whitespace-nowrap opacity-50" : "cursor-pointer whitespace-nowrap"
                }
            >
                {label}
            </label>
        </div>
    );
}

export function RatingField({ conditions, onChange, name, bare }: ConditionsProps & FieldLayout & { name: string }) {
    return (
        <div role="radiogroup" aria-label={t("common.rating")} className={FIELD}>
            {!bare && <span className={FIELD_LABEL}>{t("common.rating")}</span>}
            <div className={bare ? BARE_OPTIONS : FIELD_OPTIONS}>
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
        </div>
    );
}

/// The first two values and how many more there are, so that a button stays short however many values are chosen.
export function summary(values: readonly string[]): string {
    return values.length > 2 ? `${values.slice(0, 2).join(", ")} +${values.length - 2}` : values.join(", ");
}

/// A button that shows a condition's value and opens the condition's choices in a popover.
/// A condition that narrows or widens the listing fills the button, so what is in effect shows without opening it.
/// The search bar's buttons name the condition too; a button under the condition's label in a panel shows only the value and spans the panel.
export function ConditionButton({
    label,
    value,
    active,
    labelled = true,
    children,
}: {
    label: string;
    value: string;
    active: boolean;
    /// Whether the button shows `label`. Without it the label stays in the button's accessible name.
    labelled?: boolean;
    children: ReactNode;
}) {
    return (
        <Popover>
            <PopoverTrigger asChild>
                <Button
                    variant={active ? "default" : "outline"}
                    size="sm"
                    className={
                        labelled ? "h-8 max-w-64 shrink-0 gap-1.5" : "h-8 w-full min-w-0 justify-between gap-1.5"
                    }
                    title={`${label}: ${value}`}
                    {...(labelled ? {} : { "aria-label": `${label}: ${value}` })}
                >
                    {labelled && (
                        <>
                            <span className={active ? "opacity-70" : "text-muted-foreground"}>{label}</span>{" "}
                        </>
                    )}
                    <span className="truncate">{value}</span>
                    <ChevronDown />
                </Button>
            </PopoverTrigger>
            <PopoverContent align="start" className="w-auto max-w-72 min-w-48 gap-2">
                {children}
            </PopoverContent>
        </Popover>
    );
}

/// The button at the end of a popover that removes its condition, shown while the condition is in effect.
export function ClearButton({ onClick }: { onClick: () => void }) {
    return (
        <div className="border-t pt-1">
            <Button
                variant="ghost"
                size="sm"
                className="h-7 w-full justify-start px-2 text-xs text-muted-foreground"
                onClick={onClick}
            >
                {t("search.clear")}
            </Button>
        </div>
    );
}

/// The words the user has created, with the chosen ones even if they are no longer used.
function useTagWords(chosen: readonly string[]): string[] {
    const vocabulary = useQuery(tagVocabularyQuery);
    return [...new Set([...(vocabulary.data ?? []), ...chosen])];
}

/// The tag words in the tags' popover: a field that shows only the words containing what is typed, ignoring case,
/// a checkbox per word, one per line, and "選択を解除" while any is chosen. The chosen words stay in the conditions whatever is typed.
export function TagsChoices({ conditions, onChange, idPrefix }: ConditionsProps & { idPrefix: string }) {
    const [match, setMatch] = useState("");
    const words = useTagWords(conditions.tags);
    const needle = match.trim().toLowerCase();
    const shown = needle === "" ? words : words.filter((word) => word.toLowerCase().includes(needle));
    const toggle = (word: string, checked: boolean) =>
        onChange({
            ...conditions,
            tags: checked ? [...conditions.tags, word] : conditions.tags.filter((tag) => tag !== word),
        });
    return (
        <>
            {words.length > 0 && (
                <Input
                    type="search"
                    aria-label={t("search.filterTags")}
                    placeholder={t("search.filterTags")}
                    className="h-7"
                    value={match}
                    onChange={(event) => setMatch(event.target.value)}
                />
            )}
            {/* `relative` keeps the `sr-only` legend inside this scrolled list. */}
            <fieldset aria-label={t("common.tags")} className="relative max-h-64 overflow-y-auto">
                <legend className="sr-only">{t("common.tags")}</legend>
                {shown.length === 0 ? (
                    <span className="text-muted-foreground">
                        {words.length === 0 ? t("shelf.noTags") : t("search.noMatchingTags")}
                    </span>
                ) : (
                    <div className={BARE_OPTIONS}>
                        {shown.map((word) => (
                            <CheckField
                                key={word}
                                id={`${idPrefix}-tag-${word}`}
                                label={word}
                                checked={conditions.tags.includes(word)}
                                onCheckedChange={(checked) => toggle(word, checked)}
                            />
                        ))}
                    </div>
                )}
            </fieldset>
            {conditions.tags.length > 0 && <ClearButton onClick={() => onChange({ ...conditions, tags: [] })} />}
        </>
    );
}

/// The tags in the conditions panel and the narrow search sheet: the label above one button that shows the chosen words and opens them in a popover,
/// so the field stays one line however many words the user creates.
export function TagsField({ conditions, onChange, idPrefix }: ConditionsProps & { idPrefix: string }) {
    const words = useTagWords(conditions.tags);
    return (
        <div className={FIELD}>
            <span className={FIELD_LABEL}>{t("common.tags")}</span>
            {words.length === 0 ? (
                <span className="text-muted-foreground">{t("shelf.noTags")}</span>
            ) : (
                <ConditionButton
                    label={t("common.tags")}
                    value={conditions.tags.length === 0 ? t("search.any") : summary(conditions.tags)}
                    active={conditions.tags.length > 0}
                    labelled={false}
                >
                    <TagsChoices conditions={conditions} onChange={onChange} idPrefix={idPrefix} />
                </ConditionButton>
            )}
        </div>
    );
}

export function KindsField({
    conditions,
    onChange,
    idPrefix,
    timeline,
    bare,
    offered = ENTRY_KIND_NAMES,
}: ConditionsProps & FieldLayout & { idPrefix: string; offered?: readonly EntryKindName[] }) {
    const kinds = conditions.kinds ?? [];
    const toggle = (kind: EntryKindName, checked: boolean) => {
        const next = ENTRY_KIND_NAMES.filter((candidate) => (candidate === kind ? checked : kinds.includes(candidate)));
        onChange({ ...conditions, kinds: next.length === 0 ? undefined : next });
    };
    return (
        <fieldset aria-label={t("shelf.kinds")} className={FIELD}>
            <legend className="sr-only">{t("shelf.kinds")}</legend>
            {!bare && <span className={FIELD_LABEL}>{t("shelf.kinds")}</span>}
            <div className={bare ? BARE_OPTIONS : FIELD_OPTIONS}>
                {offered.map((kind) => (
                    <CheckField
                        key={kind}
                        id={`${idPrefix}-kind-${kind}`}
                        label={ENTRY_KIND_LABELS[kind]}
                        checked={kinds.includes(kind)}
                        disabled={timeline && kind !== "image" && kind !== "video"}
                        onCheckedChange={(checked) => toggle(kind, checked)}
                    />
                ))}
            </div>
        </fieldset>
    );
}

/// A list of exclusion patterns, each editable and removable, and a field that adds one.
function PatternList({ patterns, onChange }: { patterns: readonly string[]; onChange: (next: string[]) => void }) {
    const [draft, setDraft] = useState("");
    // A row being edited keeps its text even while it is empty, so clearing one to retype it does not remove the row.
    const [editing, setEditing] = useState<{ index: number; value: string }>();
    const commit = (index: number, value: string) => {
        const trimmed = value.trim();
        onChange(
            trimmed === ""
                ? patterns.filter((_, at) => at !== index)
                : patterns.map((candidate, at) => (at === index ? trimmed : candidate)),
        );
    };
    const add = () => {
        const pattern = draft.trim();
        if (pattern === "" || patterns.includes(pattern)) return;
        onChange([...patterns, pattern]);
        setDraft("");
    };
    return (
        <fieldset aria-label={t("shelf.excludePatterns")} className="flex flex-col gap-1">
            <legend className="sr-only">{t("shelf.excludePatterns")}</legend>
            <span className="text-xs text-muted-foreground">{t("shelf.excludePatterns")}</span>
            <div className="flex items-center gap-1">
                <Input
                    aria-label={t("shelf.excludePattern")}
                    className="h-8 min-w-0"
                    value={draft}
                    onChange={(event) => setDraft(event.target.value)}
                    onKeyDown={(event) => {
                        if (event.key === "Enter") {
                            event.preventDefault();
                            // The Enter that confirms a conversion only confirms the text.
                            if (!isComposing(event)) add();
                        }
                    }}
                />
                <Button
                    variant="outline"
                    size="sm"
                    className="h-8 shrink-0"
                    aria-label={`${t("shelf.excludePatterns")}: ${t("shelf.add")}`}
                    onClick={add}
                >
                    {t("shelf.add")}
                </Button>
            </div>
            {patterns.length === 0 ? (
                <p className="text-muted-foreground">{t("shelf.ignoreEmpty")}</p>
            ) : (
                <ul className="flex flex-col gap-1">
                    {patterns.map((pattern, index) => (
                        <li key={index} className="flex items-center gap-1">
                            <Input
                                aria-label={t("shelf.excludePattern")}
                                className="h-8 min-w-0"
                                value={editing?.index === index ? editing.value : pattern}
                                onChange={(event) => {
                                    const value = event.target.value;
                                    setEditing({ index, value });
                                    if (value.trim() !== "") commit(index, value);
                                }}
                                onBlur={() => {
                                    if (editing?.index === index) {
                                        commit(index, editing.value);
                                        setEditing(undefined);
                                    }
                                }}
                                onKeyDown={(event) => {
                                    if (event.key === "Enter") {
                                        event.preventDefault();
                                        if (editing?.index === index && !isComposing(event)) {
                                            commit(index, editing.value);
                                            setEditing(undefined);
                                        }
                                    } else if (event.key === "Escape" && editing?.index === index) {
                                        setEditing(undefined);
                                    }
                                }}
                            />
                            <Button
                                variant="ghost"
                                size="icon"
                                className="size-6 shrink-0"
                                aria-label={t("shelf.remove", { place: pattern })}
                                onClick={() => {
                                    setEditing(undefined);
                                    onChange(patterns.filter((_, at) => at !== index));
                                }}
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

function Group({ label, children }: { label: string; children: ReactNode }) {
    return (
        <section className="flex flex-col gap-2">
            <h3 className="border-b pb-1 text-xs font-semibold text-muted-foreground">{label}</h3>
            {children}
        </section>
    );
}

/// The locations and the exclusion patterns of the target group.
function TargetConditions({ conditions, onChange }: ConditionsProps) {
    const names = useLibraryNames();
    return (
        <>
            <PlaceList
                label={t("shelf.locations")}
                empty={t("shelf.everyLibrary")}
                places={conditions.locations ?? []}
                names={names}
                onChange={(next) => onChange({ ...conditions, locations: next.length === 0 ? undefined : next })}
            />
            <PatternList
                patterns={conditions.excludePatterns ?? []}
                onChange={(next) => onChange({ ...conditions, excludePatterns: next.length === 0 ? undefined : next })}
            />
        </>
    );
}

function FilterConditions({ conditions, onChange, idPrefix, timeline }: ConditionsProps & { idPrefix: string }) {
    return (
        <>
            {/* The kinds come first, as the condition used most. */}
            <KindsField conditions={conditions} onChange={onChange} idPrefix={idPrefix} timeline={timeline} />
            <RatingField conditions={conditions} onChange={onChange} name={`${idPrefix}-rating`} />
            <TagsField conditions={conditions} onChange={onChange} idPrefix={idPrefix} />
        </>
    );
}

/// The save controls of the open Shelf, shown at the end of the panel: "保存" and "元に戻す".
type SaveControls = { actions?: ReactNode };

/// The conditions panel at the bottom of the Shelf tab, below the list of Shelves, and at the bottom of the narrow drawer.
/// A handle on its top edge changes the height, by dragging or with the up and down arrow keys, and the heading folds it.
/// The height and whether it is folded are saved per device.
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
    // `unfold` turns on when a Shelf just created is opened while the same panel stays, as the create button does.
    // Correct it while drawing, because correcting it in an effect redraws twice.
    const [seenUnfold, setSeenUnfold] = useState(unfold);
    if (unfold !== seenUnfold) {
        setSeenUnfold(unfold);
        if (unfold && folded) unfoldNow();
    }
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
                // `relative` keeps the `sr-only` legends of the fields inside this scrolled body instead of placing them below it.
                <div
                    className="relative flex min-h-0 flex-col gap-3 overflow-y-auto px-3 pb-3"
                    style={{ height: height.width }}
                >
                    <Group label={t("shelf.groupType")}>
                        <TypeField type={type} onTypeChange={onTypeChange} idPrefix="shelf-panel" />
                    </Group>
                    <Group label={t("shelf.groupTarget")}>
                        <TargetConditions conditions={conditions} onChange={onChange} />
                    </Group>
                    <Group label={t("shelf.groupNarrowing")}>
                        <FilterConditions
                            conditions={conditions}
                            onChange={onChange}
                            idPrefix="shelf-panel"
                            timeline={timeline}
                        />
                    </Group>
                    {actions !== undefined && <div className="flex items-center gap-2 border-t pt-3">{actions}</div>}
                </div>
            )}
        </section>
    );
}
