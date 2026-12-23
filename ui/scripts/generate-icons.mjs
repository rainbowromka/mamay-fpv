// Генерирует иконки панели (PNG и ICO) без внешних зависимостей.
// Временная заглушка до появления настоящего логотипа.
// Запуск: node ui/scripts/generate-icons.mjs

import { deflateSync } from "node:zlib";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const outDir = join(dirname(fileURLToPath(import.meta.url)), "..", "src-tauri", "icons");
mkdirSync(outDir, { recursive: true });

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buffer) {
  let crc = 0xffffffff;
  for (const byte of buffer) crc = CRC_TABLE[(crc ^ byte) & 0xff] ^ (crc >>> 8);
  return (crc ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const typeBytes = Buffer.from(type, "ascii");
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([typeBytes, data])));
  return Buffer.concat([length, typeBytes, data, crc]);
}

// Рисунок: тёмный фон, снежные вершины — два треугольника (характер Мамая).
function pixels(size) {
  const data = Buffer.alloc(size * size * 4);
  const peak1 = { x: size * 0.32, y: size * 0.22 };
  const peak2 = { x: size * 0.72, y: size * 0.42 };
  const baseY = size * 0.9;
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      let r = 20, g = 22, b = 27; // фон
      const inTriangle = (p, halfWidth) =>
        y >= p.y &&
        y <= baseY &&
        Math.abs(x - p.x) <= ((y - p.y) / (baseY - p.y)) * halfWidth * size;
      if (inTriangle(peak1, 0.3) || inTriangle(peak2, 0.22)) {
        const p = inTriangle(peak1, 0.3) ? peak1 : peak2;
        const snow = y < p.y + (baseY - p.y) * 0.45;
        if (snow) {
          r = 235; g = 240; b = 245;
        } else {
          r = 82; g = 92; b = 110;
        }
      }
      const offset = (y * size + x) * 4;
      data[offset] = r;
      data[offset + 1] = g;
      data[offset + 2] = b;
      data[offset + 3] = 255;
    }
  }
  return data;
}

function png(size) {
  const raw = pixels(size);
  const scanlines = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) {
    scanlines[y * (size * 4 + 1)] = 0; // фильтр «нет»
    raw.copy(scanlines, y * (size * 4 + 1) + 1, y * size * 4, (y + 1) * size * 4);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // глубина
  ihdr[9] = 6; // RGBA
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr),
    chunk("IDAT", deflateSync(scanlines)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}

// ICO с PNG-данными (поддерживается Windows Vista и новее).
function ico(pngData, size) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0); // зарезервировано
  header.writeUInt16LE(1, 2); // тип: иконка
  header.writeUInt16LE(1, 4); // одно изображение
  const entry = Buffer.alloc(16);
  entry[0] = size >= 256 ? 0 : size;
  entry[1] = size >= 256 ? 0 : size;
  entry[4] = 1;  // плоскости
  entry[6] = 32; // бит на пиксель
  entry.writeUInt32LE(pngData.length, 8);
  entry.writeUInt32LE(22, 12); // смещение данных
  return Buffer.concat([header, entry, pngData]);
}

for (const size of [32, 128]) {
  const data = png(size);
  writeFileSync(join(outDir, `${size}x${size}.png`), data);
  if (size === 128) writeFileSync(join(outDir, "icon.ico"), ico(data, size));
}
console.log(`Иконки записаны в ${outDir}`);
