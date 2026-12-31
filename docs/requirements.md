# StrataIQ: refined requirements

Draft for review, 31 December 2026. It elaborates the eight points you listed. Only what is marked **Done** or **Draft** exists today.

## 1. Product in one paragraph

A person opens a building model (`.ifc`) in the browser, explores it, sees the order it could be built in, and gets an estimate of how long that would take for a chosen number of workers. They can ask questions and make simple additions by typing or speaking, and save the changed model as a new file.

## 2. Flow

| # | Step | Where it runs | Status |
|---|---|---|---|
| A | Load the model | Browser | Done |
| B | View and interact | Browser | Done |
| C | Build sequence | Rust backend | Draft |
| D | Measure quantities | Browser | New |
| E | Estimate time for a number of workers | Rust backend | New |
| F | Match materials and explain (LLM) | Rust backend calls the LLM | New |
| G | Add elements by chat or voice | LLM reads the request, browser applies it | New |
| H | Save as a new `.ifc` | Browser | New |

Each step feeds the next. After an addition (G), steps C to E run again.

## 3. Requirements

Numbers follow your list.

### R1. Load an IFC model (Done)

- Open one `.ifc` file by drag and drop or file picker.
- Support IFC2X3 and IFC4. Some older IFC 2.0 and 2x2 files cannot be opened.
- Explain clearly why a file was refused.
- Limit today: 50 MB. Several large hospital and tower models you had were over it.
- **Open:** "anyone" can mean anyone on their own computer (works today), or anyone through a web address (needs hosting, sign-in, limits and storage rules).

### R2. View and interact (Done)

- Orbit, pan, zoom, fit.
- Model tree with search; select an element, floor or building.
- Properties panel; hide, isolate, zoom to; reference lines.

### R3. Construction sequence (Draft)

- Give every element a place in an order, grouped into steps by floor and kind of work.
- Never build a part before what it sits on.
- The same model always gives the same order.
- Play, pause, step and drag through it.

Gaps:

- Partitions are built with the structure.
- Some parts touch nothing built before them, and the panel counts them.
- Large models give over 200 steps.
- The user cannot yet correct the order.
- Nobody with site experience has reviewed it.

### R4. Time and workers (New)

- Show total working days, days per step, and a finish date from a chosen start date.
- Settings: hours per day, working days per week, holidays.
- A "worker" is one person for one working day. Start with one total number with a fixed mix of trades. Separate counts per trade can follow.
- Playback can move by day as well as by step.

### R5. Worker slider and LLM estimate (New)

- Moving the slider recalculates immediately.
- Fewer workers means more days. More workers means fewer days, up to a limit:
  - curing and other waits do not shrink;
  - each activity has a largest useful crew.
- Show, for each step, whether workers or waiting limits it.
- **Proposed change to your wording:** the LLM presents and explains the estimate, but does not invent its numbers (see R6).

### R6. Estimate based on real data (New)

`time = quantity from the model × labour figure from a published source ÷ workers, plus waiting time`

- **Quantities** are measured from the shapes: volume, area, length, count and weight.
- **Materials** come from the model. Where they are missing or meaningless, the user chooses once per type.
- **Labour figures** come from a named source and edition, kept in an editable table. Proposed: CPWD's Delhi Analysis of Rates 2023 ([Volume I](https://cpwd.gov.in/WriteReadData/Publication/CPWD_DAR_Vol_I_14092023-Civil.pdf), [Volume II](https://cpwd.gov.in/WriteReadData/Publication/CPWD_DAR_Vol_II_14092023_Civil.pdf)), which CPWD calls indicative. It may not be copied without CPWD's written permission, so its figures stay out of this repository.
- Every number shows the quantity and figure behind it.
- The LLM matches model names (in any language) to rows of that table, and says when it cannot.
- A match is saved, so the same model and settings give the same result.

"Real time" means published averages. Matching your own sites would need records from past projects to adjust them.

### R7. Pouring and other site work (New)

Models show finished parts, so the work behind them has to be added by rule.

| Part | Activities added |
|---|---|
| Poured concrete | formwork, reinforcement, pouring, curing (wait), removing formwork and props |
| Masonry wall | blockwork or brickwork, curing, plaster, paint |
| Stud partition | framing, boards, joints, paint |
| Steel member | lifting and fixing |
| Door, window | fixing |
| Floor, ceiling | laying or hanging the finish |

- Concrete is assumed poured on site unless the user says precast.
- Formwork area and steel weight are usually not modelled, so they are calculated from the concrete.
- Waiting times come from [IS 456](https://law.resource.org/pub/in/bis/S03/is.456.2000.pdf). Its figures still need to be read from the standard.
- A floor can be built on once the slab below is strong enough, with props left in.

### R8. Add by chat or voice, then save (New)

- First version adds a wall, column, slab, door or window.
- The user says or types what and where: by clicking, or by floor and existing elements.
- If the request is unclear, ask. Do not guess a position or size.
- Show a preview. Change nothing until the user confirms. Allow undo.
- A door or window also cuts an opening in its wall.
- The new element appears in the tree, sequence and estimate.
- Save as a **new** file in the same IFC version. Never overwrite the original.
- Voice is turned into text first, shown to the user, then handled like typing.
- **Not in the first version:** "add anything", stairs, roofs, services, and editing or deleting existing elements.

### R9 and R10. Proposed additions (please confirm)

- **R9. Corrections.** The user can move an element to another step, change its material or quantity, and change a labour figure. Corrections are saved. Without this the estimate cannot be trusted or improved.
- **R10. Honesty.** The result is labelled as a draft estimate, and lists what was assumed, unmatched or left out.

## 4. Rules that apply everywhere

- The model file stays on the user's computer. The LLM receives only names, sizes and counts, or the chat request.
- The LLM key is kept in the backend, never in the browser.
- Voice recognition in Chrome sends audio to Google by default.
- Without the LLM or the backend, viewing still works.

## 5. Proposed as out of scope for now

Money costs, cranes and equipment, weather, site layout, excavation and temporary works that are not modelled, importing project schedules, several users editing together.

## 6. What the models can support

Tested on a duplex (`Architecture.ifc`) and an office building.

| Check | Duplex | Office |
|---|---|---|
| Main elements with a material | 155 of 156 | 203 of 204, but 134 of 135 walls are "Default Wall" |
| Stored quantities | 148 elements | none |
| Volumes measured from shapes | every wall, slab, beam and footing | every wall, slab, column and beam |
| Saved and reopened | 319 products before and after | 674 before and after |

- **Stored quantities cannot be trusted.** In the duplex, slab volumes agree with the shapes (27 of 27), but wall volumes are several times too large. So measure from the shapes.
- The save test compared product counts and IFC version only, not every property, and did not use a second viewer.

## 7. How this differs from the earlier plan

An earlier feasibility plan, not kept in this repository, planned around importing a schedule and comparing it with a baseline, and deferred creating geometry. These requirements instead estimate time from the model itself, and add elements (R8). Its idea that chat produces typed commands, previewed before they are applied, still fits.

## 8. Suggested phases

| Phase | Covers | Finished when |
|---|---|---|
| 1. Quantities and time | R4, R5 slider, R6, R7 | A wall and a slab checked by hand agree within 5%, and fewer workers never gives less time |
| 2. LLM matching and explanation | R5, R6 | Each material is matched or reported as unmatched, and repeat runs agree |
| 3. Corrections | R9, R10 | A correction changes the estimate and is still there on reopening |
| 4. Chat editing and saving | R8 | The saved file opens in a second IFC viewer with the new element |
| 5. Voice | R8 | A spoken request gives the same preview as the typed one |

## 9. Decisions needed

| # | Question | Suggested answer |
|---|---|---|
| 1 | Where are the sites, and whose labour figures? | India, CPWD |
| 2 | Own computer only, or online for others? | Own computer first |
| 3 | One worker number, or per trade? | One number first |
| 4 | Is the proposed change to R5 acceptable? | Yes |
| 5 | Are R9 and R10 wanted? | Yes |
| 6 | Which LLM is your company happy to send model names to? | Needed by phase 2 |
| 7 | Should chat also edit and delete? | Later |
