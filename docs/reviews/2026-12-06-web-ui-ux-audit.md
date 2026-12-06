# Review of the Web Client Against a UI/UX Checklist

## 1. About This Review

This document records an audit of the web client's interface against a general UI/UX checklist: whether states are visible, whether Japanese input is handled before Enter acts, whether errors stay where the owner can read them, and whether operations have more than one way in.
It is not a review of the client's design structure or of its API use.

### 1.1 Division of Responsibility Between Documents

| Document | What it covers |
| --- | --- |
| This document | The reviewed scope, viewpoints, basis, findings, judgment, and subsequent handling |
| [Client Design](../design/client.md#1-about-this-document) | The screen structure and the decisions that R-6 and R-7 question. Destination for the design findings |
| [issues.md](../issues.md) | Destination for the defects |
| [reviews.md](../reviews.md) | The review history and transcription status |

[design.md](../design.md#11-division-of-responsibility-between-documents) holds the map of the document family.

### 1.2 Review Date and Subject

- Review date: 2026-12-06
- Review type: audit review
- Target commit: `83aad5d3d0b73d16e73396ea99e971eab7a3a723`
- Reviewer: Claude Code (Claude Opus 5.5)
- Independent verification: GPT-6 Luna (read-only verifier) on 2026-12-06; verdict: pass. It did not rerun the browser measurements
- Checklist: `references/quick-reference.md` of the ui-ux-pro-max skill (https://github.com/nextlevelbuilder/ui-ux-pro-max-skill) at commit `f76d1653d7467fc11fb9d9d79295a421c92ab958`. Its `references/pro-rules.md` declares itself for native and mobile apps and was used only as a cross-check
- Method: source-first reading, then measurement in Chromium (Playwright, 1440×900) of the states that reading could not settle. The daemon was the debug build of the target commit, serving the production build of `ui-web` over a test Library of 36 generated PNG files. Contrast ratios are WCAG relative-luminance ratios computed from the computed styles, and for focus rings also from the pixels of a screenshot of the focused element

## 2. Scope and Viewpoints

### 2.1 What Was Examined

The non-test `.tsx` and `.ts` files under [ui-web/src/components](../../ui-web/src/components/AppShell.tsx#L1), [ui-web/src/pages](../../ui-web/src/pages/BrowsePage.tsx#L1), and the parts of [ui-web/src/library](../../ui-web/src/library/entryActions.ts#L1) that the findings cite, together with [index.css](../../ui-web/src/index.css#L1), [main.tsx](../../ui-web/src/main.tsx#L1), [i18n/index.ts](../../ui-web/src/i18n/index.ts#L1), and the English messages in [en.ts](../../ui-web/src/i18n/locales/en.ts#L1).
The generated shadcn primitives in `components/ui` were read only for their focus and disabled classes.

The scope was cut by checklist category.
Accessibility, Performance, Layout and Responsive, Typography and Color, Animation, Forms and Feedback, and Navigation Patterns were applied in full.
Touch and Interaction was applied only to what a narrow screen offers: browsing, the Shelves and search, and the viewer ([Client Design §2](../design/client.md#2-responsibilities-and-boundaries)).
Style Selection was applied only to consistency and to emoji used as icons, because the visual style is already decided in [Client Design §3.1](../design/client.md#31-web).

### 2.2 What Was Not Examined

- Charts and Data, because the client draws no charts
- The rest of Style Selection (matching the style to the product type and choosing a palette), for the reason in §2.1
- Touch target sizes on wide screens, because the wide layout targets a pointer
- Browsers other than Chromium. How `outline: auto` is drawn is up to the browser, so the viewer's focus result in §5 holds only for Chromium
- Behavior with a real screen reader and with a real IME. R-3 rests on reading the code only
- Layout at 375 CSS px and in landscape, and the measured performance of large Libraries, for lack of time
- The iOS app, the daemon, and the test files, which are out of scope

Observations of lower severity were raised during the review but, by the owner's decision, are not recorded as findings: icon buttons on narrow screens are 28 to 32 CSS px against the checklist's 44, the tag remove button is 12 CSS px, names in the tree and the Shelf list are truncated without a full-text path, the viewer uses text glyphs (`‹ › × ▶ ▾ ▸`) beside Lucide icons, Radix open and close animations and the hover flipbook do not follow `prefers-reduced-motion`, a cut Entry is shown only by opacity, and the browse screen has no `h1` and no skip link.

### 2.3 Viewpoints

- Whether selection and focus are distinguishable at the 3:1 non-text contrast in both color schemes
- Whether text inputs let IME composition finish before Enter acts
- Whether an error stays readable near its cause, and whether an unavailable action says why
- Whether operations offered by dragging, or hidden on narrow screens, have an alternative or an explanation
- Whether interactive elements have accessible names and dialogs manage focus

## 3. Overall Assessment

The client is usable as it stands: names, dialog focus, and the language attribute are in order, and the dark scheme passes the focus check.
The weak point is the visibility of state in the light scheme. A selected Entry differs from the page by 1.09:1 and the focus ring by 2.58:1, which matters most when the owner classifies many Entries with the keyboard, the work the web client exists for (R-1, R-2).
The input and feedback defects (R-3 to R-5) are local and can be fixed independently.

## 4. Findings

| ID | Summary | Type | Confidence | Handling |
| --- | --- | --- | --- | --- |
| [R-1](#r-1) | A selected Entry is barely distinguishable from an unselected one | Defect | High | issues.md |
| [R-2](#r-2) | Focus indicators in the light scheme are below 3:1 | Defect | High | issues.md |
| [R-3](#r-3) | Enter that confirms IME composition adds or commits an exclusion pattern | Defect | Medium | issues.md |
| [R-4](#r-4) | The name dialog disables its button without saying why, and reports server rejections away from the field | Defect | High | issues.md |
| [R-5](#r-5) | Error toasts disappear after four seconds | Defect | High | issues.md |
| [R-6](#r-6) | Shelves can be reordered only by dragging | Design issue | High | Client Design §5.2 |
| [R-7](#r-7) | Narrow screens drop Entry operations without saying so | Design issue | High | Client Design §5.2 |

R-1 and R-2 share a cause: the state colors are shadcn's neutral defaults (`--accent` and `--ring`), so one change to the tokens or to the tile and row classes fixes both.
R-4 and R-5 are the same question of where an error is shown and for how long, and are efficient to settle together.
R-3 stands alone; [EntryTags.tsx](../../ui-web/src/components/EntryTags.tsx#L101) already has the fix.
R-6 and R-7 ask whether two documented decisions still hold.

<a id="r-1"></a>
### R-1. A Selected Entry Is Barely Distinguishable from an Unselected One

**Type: Defect** / **Confidence: High**

**Location**

[Tile.tsx](../../ui-web/src/components/Tile.tsx#L58), [List.tsx](../../ui-web/src/components/List.tsx#L316), and the tokens `--accent` at [index.css](../../ui-web/src/index.css#L64) and [index.css](../../ui-web/src/index.css#L99), `--foreground` at [index.css](../../ui-web/src/index.css#L53) and [index.css](../../ui-web/src/index.css#L88), and `--accent-foreground` at [index.css](../../ui-web/src/index.css#L65) and [index.css](../../ui-web/src/index.css#L100).

**What is wrong**

Selection is shown only by the `bg-accent` and `text-accent-foreground` colors. There is no border, ring, or mark.

**Basis**

Measured on a selected folder tile: `oklch(0.97 0 0)` against the page `oklch(1 0 0)` is 1.09:1 in the light scheme, and `oklch(0.269 0 0)` against `oklch(0.145 0 0)` is 1.31:1 in the dark scheme.
The thumbnail frame covered 47,524 of the tile's 51,884 square CSS px, so the color shows only in the strip around the name.
The text color changes from `--foreground` to `--accent-foreground`, `oklch(0.145 0 0)` to `oklch(0.205 0 0)` in the light scheme and `oklch(0.985 0 0)` in both in the dark scheme, so the name does not mark the selection either.
List rows use the same classes and were not measured separately.

**Impact**

The checklist's `state-clarity` and the 3:1 non-text contrast are not met in either scheme. When many Entries are selected with the keyboard, the owner cannot see which are in the selection; only the counts in the status bar and the info panel tell how many.

**Handling**

Transcribe to issues.md as `selection-is-shown-only-by-color`. Show selection with a mark that does not depend on the background color, such as a `primary` ring or a check overlay on the thumbnail.

<a id="r-2"></a>
### R-2. Focus Indicators in the Light Scheme Are Below 3:1

**Type: Defect** / **Confidence: High**

**Location**

[index.css](../../ui-web/src/index.css#L69) (`--ring: oklch(0.708 0 0)`), used by [Tile.tsx](../../ui-web/src/components/Tile.tsx#L58), [List.tsx](../../ui-web/src/components/List.tsx#L316), and [button.tsx](../../ui-web/src/components/ui/button.tsx#L7).

**What is wrong**

The focus ring of tiles and rows and the focus border of shadcn buttons are drawn in `--ring`, whose contrast against the light page is too low. The 3 px `ring-ring/50` around buttons is lower still.

**Basis**

Measured in the light scheme from screenshot pixels: the tile ring is `#a1a1a1` against `#ffffff`, 2.58:1, and 2.37:1 against a selected tile; the most contrasting pixel around the focused Search button is the same `#a1a1a1`, 2.58:1, while its `ring-ring/50` computes to 1.54:1.
In the dark scheme the same elements measured 4.18:1 and pass.

**Impact**

Keyboard focus is hard to follow whenever the OS chooses the light scheme. `focus-states` and `focus-appearance` of the checklist are not met.

**Handling**

Transcribe to issues.md as `light-focus-ring-below-three-to-one`. Darken the light `--ring`, or give focus its own token, so that the ring reaches 3:1 against both the page and `--accent`.

<a id="r-3"></a>
### R-3. Enter That Confirms IME Composition Adds or Commits an Exclusion Pattern

**Type: Defect** / **Confidence: Medium**

**Location**

[ShelfConditionsPanel.tsx](../../ui-web/src/components/ShelfConditionsPanel.tsx#L333) (the add field) and [ShelfConditionsPanel.tsx](../../ui-web/src/components/ShelfConditionsPanel.tsx#L371) (each existing pattern).

**What is wrong**

Both handlers act on `event.key === "Enter"` without checking `isComposing`. An Enter that a browser delivers while composition is active adds the unconfirmed text as a pattern, or commits it.

**Basis**

Confirmed in the code that neither handler has the guard that [EntryTags.tsx](../../ui-web/src/components/EntryTags.tsx#L101) has, whose comment records the same concern for tags.
Not reproduced: no IME was available in the headless browser, and whether a browser delivers the confirming Enter with `key === "Enter"` differs by browser and platform.

**Impact**

Exclusion patterns are names typed by the owner, often in Japanese. A wrong pattern changes what a Shelf lists until it is noticed and removed.

**Handling**

Transcribe to issues.md as `exclusion-patterns-ignore-ime-composition`. In both handlers, cancel Enter's default first and then neither add nor commit while `isComposing` is true or `keyCode` is 229, as the checklist's `ime-composition-enter` describes.

<a id="r-4"></a>
### R-4. The Name Dialog Disables Its Button Without Saying Why, and Reports Server Rejections Away from the Field

**Type: Defect** / **Confidence: High**

**Location**

[NameDialog.tsx](../../ui-web/src/components/NameDialog.tsx#L44), [NameDialog.tsx](../../ui-web/src/components/NameDialog.tsx#L60), [NameDialog.tsx](../../ui-web/src/components/NameDialog.tsx#L117), and [entryActions.ts](../../ui-web/src/library/entryActions.ts#L20).

**What is wrong**

`validateName` returns the reason (`empty`, `slash`, or `dot`), but the dialog only uses whether it is defined, to disable the button. A name that already exists (`409`) or is locked (`403`) is reported in a toast, and focus returns to the field without a message beside it.

**Basis**

Confirmed in the code: `validateName` has no caller that reads its value other than as a truthy test, here and in [upload.ts](../../ui-web/src/library/upload.ts#L202), and the `nameDialog` messages in [en.ts](../../ui-web/src/i18n/locales/en.ts#L111) have no text for the three reasons.

**Impact**

Typing `/` in a new folder's name leaves an unexplained disabled button. The checklist's `submit-not-pre-disabled`, `error-placement`, and `error-clarity` are not met.

**Handling**

Transcribe to issues.md as `name-dialog-hides-why-it-cannot-submit`. Show the reason and the server's rejection below the field and connect it with `aria-describedby`.

<a id="r-5"></a>
### R-5. Error Toasts Disappear After Four Seconds

**Type: Defect** / **Confidence: High**

**Location**

[main.tsx](../../ui-web/src/main.tsx#L43) and [Viewer.tsx](../../ui-web/src/components/Viewer.tsx#L686) (the `Toaster`s, with no duration), and error toasts such as [TransferProvider.tsx](../../ui-web/src/components/TransferProvider.tsx#L121), [TransferProvider.tsx](../../ui-web/src/components/TransferProvider.tsx#L126), [DeleteDialog.tsx](../../ui-web/src/components/DeleteDialog.tsx#L60), and [dnd.ts](../../ui-web/src/library/dnd.ts#L173).

**What is wrong**

Error toasts use sonner's default lifetime and close by themselves.

**Basis**

Neither the `Toaster` nor the calls set `duration`, so sonner's `TOAST_LIFETIME` of 4000 ms applies (https://github.com/emilkowalski/sonner/blob/v2.0.8/src/index.tsx#L31; the installed version is 2.0.8).
A paste that finishes before the response is not handed to the activity panel: only a running Operation is ([entryActions.ts](../../ui-web/src/library/entryActions.ts#L163), [TransferProvider.tsx](../../ui-web/src/components/TransferProvider.tsx#L110)), and a finished one contributes one error to the toast ([entryActions.ts](../../ui-web/src/library/entryActions.ts#L164)), built from the first of its failed Entries ([entryActions.ts](../../ui-web/src/library/entryActions.ts#L44)). Requests rejected outright are reported in the same toast. A paste still running when the response arrives goes to the activity panel, which keeps its failed Entries ([Client Design §3.7](../design/client.md#37-entry-operations)).
The same lifetime applies to the failures of deletion, dropping, renaming ([NameDialog.tsx](../../ui-web/src/components/NameDialog.tsx#L60)), and saving preferences ([preferences.ts](../../ui-web/src/library/preferences.ts#L127)).

**Impact**

When a paste that finished before the response fails, or a request is rejected, the reason is readable for four seconds and then gone, with nothing else keeping it. The checklist's `persistent-errors` is not met.

**Handling**

Transcribe to issues.md as `error-toasts-close-by-themselves`. Keep error toasts until dismissed and give them a close button, or pass a paste that finished before the response to the activity panel as well.

<a id="r-6"></a>
### R-6. Shelves Can Be Reordered Only by Dragging

**Type: Design issue** / **Confidence: High**

**Location**

[ShelfList.tsx](../../ui-web/src/components/ShelfList.tsx#L149) (the drag source), [ShelfList.tsx](../../ui-web/src/components/ShelfList.tsx#L100) (the reorder on drop), and [ShelfList.tsx](../../ui-web/src/components/ShelfList.tsx#L197) (the context menu, which offers only renaming and deleting).

**What is wrong**

There is no keyboard or single-pointer way to reorder Shelves.

**Basis**

[Client Design §3.6](../design/client.md#36-shelves-and-search) decides that a Shelf "is reordered by dragging it in the list", and the code follows it. The checklist's `dragging-alternative` (WCAG 2.2 success criterion 2.5.7, level AA) asks for an alternative to every author-controlled drag.

**Impact**

Reordering is out of reach from the keyboard. Other drags in the client have alternatives: Entries move by cut and paste, and the resize handles take arrow keys.

**Handling**

Transcribe to Client Design §5.2 as a deferred item on whether to add "move up" and "move down" to the Shelf context menu. Decide it when the Shelf list's keyboard operation is next revised.

<a id="r-7"></a>
### R-7. Narrow Screens Drop Entry Operations Without Saying So

**Type: Design issue** / **Confidence: High**

**Location**

[EntryMenu.tsx](../../ui-web/src/components/EntryMenu.tsx#L222) (the toolbar's Entry operations), [EntryMenu.tsx](../../ui-web/src/components/EntryMenu.tsx#L55) (the context menu), and [BrowsePage.tsx](../../ui-web/src/pages/BrowsePage.tsx#L122) and [BrowsePage.tsx](../../ui-web/src/pages/BrowsePage.tsx#L134) (renaming and deleting by key).

**What is wrong**

On a narrow screen the operations that change Entries are not rendered, and nothing tells the owner that they exist on a wide screen.

**Basis**

[Client Design §3.1](../design/client.md#31-web) decides that narrow screens do not show these operations, and the code follows it. The checklist's `empty-nav-state` asks that an unavailable destination explain why instead of being hidden silently.

**Impact**

An owner who looks for rename or delete on a phone finds no trace of them and cannot tell a missing feature from a missing permission.

**Handling**

Transcribe to Client Design §5.2 as a deferred item on whether a narrow screen should state where the operations are. Decide it together with the next change to the narrow layout.

## 5. What Was Checked and Found Sound

- The viewer's own `<button>` elements have no focus class and inherit `outline-ring/50` from [index.css](../../ui-web/src/index.css#L122), which computes to 2.53:1 on the viewer's black. Chromium draws `outline: auto` with an added white ring, and the screenshot pixels around the focused Close button reached 21:1. Other browsers were not checked (§2.2).
- Icon-only controls have names. All eleven shadcn icon buttons (`size="icon"`) outside `components/ui`, found by search, carry an `aria-label` within a few lines, for example [Toolbar.tsx](../../ui-web/src/components/Toolbar.tsx#L134) and [ShelfPage.tsx](../../ui-web/src/pages/ShelfPage.tsx#L703); so do the viewer's own icon-only buttons: previous and next ([Viewer.tsx](../../ui-web/src/components/Viewer.tsx#L644), [Viewer.tsx](../../ui-web/src/components/Viewer.tsx#L653)), the four of the rating pad ([Viewer.tsx](../../ui-web/src/components/Viewer.tsx#L734) to [Viewer.tsx](../../ui-web/src/components/Viewer.tsx#L762)), and those of the header ([Viewer.tsx](../../ui-web/src/components/Viewer.tsx#L848) to [Viewer.tsx](../../ui-web/src/components/Viewer.tsx#L930)). The accessibility snapshot of the browse screen named every button.
- The viewer's [Modal](../../ui-web/src/components/Modal.tsx#L24) opens with `showModal`, keeps Tab inside ([Modal.tsx](../../ui-web/src/components/Modal.tsx#L46)), closes on Escape through `cancel` ([Modal.tsx](../../ui-web/src/components/Modal.tsx#L40)), and returns focus to the opener ([Modal.tsx](../../ui-web/src/components/Modal.tsx#L29)).
- `<html lang>` follows the chosen language ([i18n/index.ts](../../ui-web/src/i18n/index.ts#L44)), so the Japanese UI is not announced as English despite `lang="en"` in `index.html`.
- The gallery strip's smooth scrolling yields to `prefers-reduced-motion` ([GalleryStrip.tsx](../../ui-web/src/components/GalleryStrip.tsx#L162)).
- Focus seemed to land on a nameless element after the "Thumbnail height" handle. `document.activeElement` there was `body`: Tab had passed the last focusable element and wrapped, so no unnamed control takes focus.

## 6. Afterwards

- 2026-12-06: Transcribed R-1 to R-5 to issues.md under the slugs named in their Handling. Web UI Design (design/web-ui.md) now states the rules they are measured against, taking its numbers from WCAG 2.2 instead of the checklist
- 2026-12-06: R-6 was decided instead of deferred: a Shelf's context menu gets "上へ移動" (Move up) and "下へ移動" (Move down) (Client Design §3.6, C23 of its §6.2; Web UI Design §8.1 "Give Every Drag a Single-Pointer Alternative, Including the Shelf Reorder")
- 2026-12-06: R-7 was decided instead of deferred: a narrow screen does not explain the operations it leaves out, because Pxna has one owner who knows the split; the decision is reconsidered if Pxna gains other users (Web UI Design §8.1 "Do Not Explain the Operations a Narrow Screen Leaves Out")
