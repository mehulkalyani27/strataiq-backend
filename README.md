# StrataIQ backend

Works out the order in which a building model could be built and estimates how long that takes. It uses fixed rules, so the same model always gives the same answer. There is no database and no LLM, and it stores nothing.

## Run

```sh
cargo run --release
```

It listens on `127.0.0.1:4000`. Set `BIND_ADDR` to change that, and update the rewrite in `../strataiq-frontend/next.config.ts` to match.

`scripts/package.sh` builds the viewer and this service into one zip in `dist/`, which runs without Node or Rust. The service then serves the viewer from the `web` folder beside it.

## Labour file

Time estimates need worker-days for each task. Copy `labour.example.csv` to `labour.csv` and fill in `worker_days` and `source`. A row left blank is allowed, and its work is listed as having no time. The file is read on every request, so a changed figure counts straight away.

`labour.csv` is ignored by Git. Published figures often may not be copied, so check before sharing one.

`LABOUR_FILE` and `WEB_DIR` override where the service looks for the file and the viewer.

## API

`POST /api/sequence` takes each element's class, storey and bounding box (metres, Y up) and returns ordered steps. Each step lists the earlier steps it waits for in `after`.

```json
{ "elements": [{ "id": 1, "class": "IfcColumn", "storey": 7, "facade": false, "min": [0, 0, 0], "max": [0.3, 3, 0.3] }] }
```

`POST /api/estimate` takes the same elements with quantities measured from their shapes: `volume`, `side` (upright faces), `top` (upward faces), `opening` (door or window area, or null) and `layers` (`material` and `thickness`). Optional `settings` hold the assumptions. It returns the activities with their start and end days, the days needed for 1 to 200 workers, the work it couldn't time, and the versions of the rules and labour file.

`GET /api/health` returns the version. Errors are `{ "error": "..." }`.

## Order rules

1. The frame grows from the ground. A part can be built once it touches something already built, and the lowest goes first. Nothing is built before what it sits on. At each level reinforcement comes first, then the beams and floor slab, then the columns and walls standing on them.
2. Then windows, doors and facade parts, floor by floor.
3. Then ceilings, floor finishes and railings.
4. Then furniture, services and anything else.

Parts that touch nothing already built are still placed, and listed in `unconnected`.

## Time rules

- Time is quantity x worker-days per unit, shared between the workers who fit, plus waiting.
- Poured concrete adds formwork, reinforcement and pouring. Slabs with a floor or beam beneath them need forms and props underneath. Slabs on the ground need edge forms only.
- Waiting for forms, props and curing follows IS 456:2000, clauses 11.3.1 and 13.5.1. It counts calendar days, while work counts working days.
- Workers go to the most urgent work each day, and work that has started is finished first. More workers never take longer.
- These are assumptions, not published figures: floor area per worker, steel per cubic metre, days before building on a new slab, and drying time.
- A material that isn't recognised is listed, never guessed. Names are matched in English only.

## Limits

Excavation, scaffolding, services, furniture, windows, railings and timber framing have no time, so a real job takes longer. When only a few elements are timed, the total says little.

The result is a draft for a person to check. Touching is judged from bounding boxes, so sloped parts can give false contacts. Every wall counts as structure, because models often don't say which walls are partitions.

## Test

```sh
cargo test
```
