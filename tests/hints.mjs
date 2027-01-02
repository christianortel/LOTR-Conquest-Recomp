// node hints.mjs <game folder> <folder to fill>: two mods for tests/hints.sh, made out of this PC's
// own copy of the game: in Training the first hint is another one. "Four" shows four boxes at once,
// "Pause" one that stops the game. What they hold never leaves the folder of the test.
import fs from "fs";
import path from "path";
import zlib from "zlib";
const [game, out] = process.argv.slice(2);
const TABLE = Uint32Array.from({ length: 256 }, (_, i) => { let c = i << 24; for (let k = 0; k < 8; k++) c = (c << 1) ^ (c & 0x80000000 ? 0x04c11db7 : 0); return c >>> 0; });
const hash = (s) => { let c = 0xffffffff; for (const l of s.toLowerCase()) c = ((c << 8) ^ TABLE[((c >>> 24) ^ l.charCodeAt(0)) & 255]) >>> 0; return ~c >>> 0; };
const WALK = 0x6baa8c, BOXES = { Four: 0x6bb682, Pause: 0x6bea98 }; // the hint for walking; a switch for four; "Block Breaker"
for (const [name, other] of Object.entries(BOXES)) {
    const file = fs.readFileSync(path.join(game, "Levels/Training.PAK"));
    const [at, , packed] = [0x1c, 0x20, 0x24].map((o) => file.readUInt32LE(o));
    const level = zlib.inflateSync(file.subarray(at, at + packed));
    let changed = 0;
    for (let p = 0; p < level.length - 24; p += 4) {
        if (level.readUInt32LE(p) !== 0x4d414704) continue;
        const [types, typesAt, objects, objectsAt] = [4, 8, 12, 16].map((o) => level.readUInt32LE(p + o));
        if (objects < 1000 || objects > 20000) continue;
        const fields = {}, records = [];
        for (let i = 0, q = p + typesAt; i < types; i++) {
            const kind = level.readUInt32LE(q), count = level.readUInt16LE(q + 4), own = (fields[kind] = {});
            q += 12;
            for (let k = 0; k < count; k++, q += 12) own[level.readUInt32LE(q)] = level.readUInt32LE(q + 8);
        }
        for (let i = 0, q = p + objectsAt; i < objects; i++) { records.push([q + 16, fields[level.readUInt32LE(q + 4)] ?? {}]); q += 16 + level.readUInt16LE(q + 8); }
        const [target, input] = ["Target", "Input"].map(hash);
        const orders = records.filter(([, f]) => target in f && input in f).map(([a, f]) => [a + f[target], a + f[input]]);
        // How others call the switch for four; a box is called as the one for walking is.
        const call = orders.map(([t, i]) => [level.readUInt32LE(t), level.readUInt32LE(i)]).find(([t]) => t === other)[1];
        for (const [t, i] of orders) if (level.readUInt32LE(t) === WALK && level.readUInt32LE(i) === hash("Activate")) { level.writeUInt32LE(other, t); level.writeUInt32LE(call, i); changed++; }
    }
    const again = zlib.deflateSync(level, { level: 9, memLevel: 9 });
    if (changed !== 1) throw new Error(`${name}: ${changed} changed`);
    // It may have become larger than its place, so it stands at the end; parts begin at 0x800.
    const end = Math.ceil(file.length / 0x800) * 0x800, whole = Buffer.alloc(end + Math.ceil(again.length / 0x800) * 0x800);
    file.writeUInt32LE(end, 0x1c); file.writeUInt32LE(again.length, 0x24);
    file.copy(whole); again.copy(whole, end);
    const to = path.join(out, "mods", name, "Levels"); fs.mkdirSync(to, { recursive: true });
    fs.writeFileSync(path.join(to, "Training.PAK"), whole); fs.copyFileSync(path.join(game, "Levels/Training.BIN"), path.join(to, "Training.BIN"));
}
