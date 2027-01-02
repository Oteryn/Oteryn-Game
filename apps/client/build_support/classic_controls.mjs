// Generate the six original Oteryn fallback controls. No game installation needed.
// Run with Node 22+ from any directory. Without --write this only verifies files.
import { readFileSync, writeFileSync } from 'node:fs';
import { crc32, deflateSync } from 'node:zlib';

const root = new URL('../installer/ui-assets/images/', import.meta.url);
const write = process.argv.includes('--write');
const gray = v => [v, v, v, 255];
const word = n => {
    const bytes = Buffer.alloc(4);
    bytes.writeUInt32BE(n);
    return bytes;
};
function chunk(tag, data) {
    const body = Buffer.concat([Buffer.from(tag), data]);
    return Buffer.concat([word(data.length), body, word(crc32(body))]);
}

function control(file, size, pixel) {
    const rows = [];
    for (let y = 0; y < size; y++) {
        rows.push(0); // PNG scanline with no filter
        for (let x = 0; x < size; x++) rows.push(...pixel(x, y));
    }
    const header = Buffer.concat([word(size), word(size), Buffer.from([8, 6, 0, 0, 0])]);
    const png = Buffer.concat([
        Buffer.from('89504e470d0a1a0a', 'hex'),
        chunk('IHDR', header),
        chunk('IDAT', deflateSync(Buffer.from(rows), { level: 0 })),
        chunk('IEND', Buffer.alloc(0)),
    ]);
    const path = new URL(file, root);
    if (write) writeFileSync(path, png);
    else if (!readFileSync(path).equals(png)) throw Error('Stale fallback control: ' + file);
}

// Single-pixel edges remain intact even in the smallest nine-sliced frames.
function bevel(size, near, far, face) {
    return (x, y) => {
        if (!x || !y) return gray(near);
        if (x === size - 1 || y === size - 1) return gray(far);
        return face(x, y);
    };
}
const classic = 'skin/classic/';
control('1pixel-down-frame.png', 8, bevel(8, 27, 105, () => gray(55)));
control(classic + 'dialog-frame-borderimage.png', 28,
    bevel(28, 119, 24, (x, y) => gray(71 + (x * 17 + y * 23 + x * y) % 5)));

// Use the same relief and grain as ui::classic_buttons.
for (const down of [false, true]) {
    const face = (x, y) => {
        const grain = (x * 37 + y * 13 + x * y * 17) % 7;
        return gray(grain + (down ? 48 + Math.floor(y / 2) : 84 - y));
    };
    control(classic + (down ? 'button-grey-down.png' : 'button-grey-up.png'),
        20, bevel(20, down ? 24 : 131, down ? 102 : 21, face));
}

for (const checked of [false, true]) {
    const face = (x, y) => {
        const row = x < 7 ? x + 4 : 18 - x;
        if (checked && x >= 3 && x <= 12 && Math.abs(y - row) <= 1) {
            return gray(y === row + 1 ? 180 : 238);
        }
        return gray(48);
    };
    control(classic + (checked ? 'checkbox-checked.png' : 'checkbox-unchecked.png'),
        16, bevel(16, 22, 111, face));
}
