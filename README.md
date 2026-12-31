# StrataIQ backend

Works out the order in which a building model could be built. It uses fixed rules, so the same model always gives the same order. There is no database and no LLM, and it stores nothing.

## Run

```sh
cargo run --release
```

It listens on `127.0.0.1:4000`. Set `BIND_ADDR` to change that, and update the rewrite in `../strataiq-frontend/next.config.ts` to match.

## API

`POST /api/sequence` takes each element's class, storey and bounding box (metres, Y up) and returns ordered steps.

```json
{ "elements": [{ "id": 1, "class": "IfcColumn", "storey": 7, "facade": false, "min": [0, 0, 0], "max": [0.3, 3, 0.3] }] }
```

## Rules

1. The frame grows from the ground. A part can be built once it touches something already built, and the lowest goes first. Nothing is built before what it sits on. At each level reinforcement comes first, then the beams and floor slab, then the columns and walls standing on them.
2. Then windows, doors and facade parts, floor by floor.
3. Then ceilings, floor finishes and railings.
4. Then furniture, services and anything else.

Parts that touch nothing already built are still placed, and listed in `unconnected`.

## Limits

The result is a draft for a person to check. Touching is judged from bounding boxes, so sloped parts can give false contacts. Every wall counts as structure, because models often don't say which walls are partitions.

## Test

```sh
cargo test
```
