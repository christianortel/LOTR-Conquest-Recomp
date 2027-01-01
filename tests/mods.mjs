// node mods.mjs <game folder> <folder to fill>: makes small mods for tests/mods.sh out of this PC's
// own copy of the game. What they hold never leaves the folder of the test.
import fs from "fs";
import path from "path";
const [game, out] = process.argv.slice(2);
const put = (name, data) => { const p = path.join(out, "mods", name); fs.mkdirSync(path.dirname(p), { recursive: true }); fs.writeFileSync(p, data); };
const copy = (from, name) => { const p = path.join(out, "mods", name); fs.mkdirSync(path.dirname(p), { recursive: true }); fs.copyFileSync(path.join(game, from), p); };

// A loading picture of gold and black squares: 1024 x 2048, DXT1, 4 x 4 points in 8 bytes.
const dds = fs.readFileSync(path.join(game, "Flash/loadscreen_training.dds"));
const wide = dds.readUInt32LE(16) / 4;
for (let n = 0, at = 128; at + 8 <= dds.length; n++, at += 8) {
    const gold = ((n % wide >> 4) + (Math.floor(n / wide) >> 4)) % 2;
    dds.writeUInt16LE(gold ? 0xfe60 : 0, at); dds.writeUInt16LE(gold ? 0xfe60 : 0, at + 2); dds.writeUInt32LE(0, at + 4);
}
put("Gold Squares/Gold Squares 1.0/flash/LoadScreen_Training.dds", dds);
put("Gold Squares/Gold Squares 1.0/mod.ini", "name = Gold Squares\r\nauthor = the test\r\nversion = 1.0\r\nabout = A loading picture nobody can miss.\r\n");

// One bank of sounds as a file of its own, taken from the large archive (see launcher/app/src/music.rs).
const file = fs.openSync(path.join(game, "Audio/sound.pck"), "r");
const part = (at, size) => { const b = Buffer.alloc(size); fs.readSync(file, b, 0, size, at); return b; };
const head = part(0, 24);
const banks = part(24 + head.readUInt32LE(12), head.readUInt32LE(16));
const id = [..."ui"].reduce((h, c) => (Math.imul(h, 16777619) ^ c.charCodeAt(0)) >>> 0, 2166136261);
let found = 0;
for (let n = 0, at = 4; n < banks.readUInt32LE(0); n++, at += 24) {
    const [name, block, size, , start] = [0, 4, 8, 12, 16].map((d) => banks.readUInt32LE(at + d));
    if (name !== id) continue;
    const bank = part(start * block, size);
    if (bank.toString("latin1", 0, 4) !== "BKHD") throw new Error("this is no bank");
    put("Own Sounds/Audio/English(US)/UI.bnk", bank); found++;
}
if (!found) throw new Error("the bank UI is not in the archive");

// The Training level as a whole, and once more as a patch on top of itself.
for (const end of ["BIN", "PAK"]) { copy(`Levels/Training.${end}`, `Whole Level/Levels/Training.${end}`); copy(`Levels/Training.${end}`, `Patch/Levels/Training.${end}.mini`); }
copy("Video/logo/tolkien.bik", "Film/Video/logo/ea.bik");
// A picture that is broken off, and one that is empty.
put("Broken/Flash/loadscreen_Training.dds", dds.subarray(0, 5000)); put("Broken/Flash/filler.gfx", "");
