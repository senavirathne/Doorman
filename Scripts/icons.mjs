// Makes the icons for Windows from the drawings. It needs Playwright, whose browser draws them:
//
//   node Scripts/icons.mjs
//
// Each file has all sizes that Windows shows, so that none is blurred.

import { readFileSync, writeFileSync } from "node:fs"
import { createRequire } from "node:module"
import { fileURLToPath } from "node:url"

const { chromium } = createRequire(import.meta.url)("playwright")
const app = fileURLToPath(new URL("../App/", import.meta.url))
const text = name => readFileSync(app + name, "utf8")

const browser = await chromium.launch()
const page = await browser.newPage()

async function draw(svg, size) {
    await page.setViewportSize({ width: size, height: size })
    await page.setContent(`<style>body { margin: 0 } svg { display: block; width: ${size}px }</style>${svg}`)
    return page.screenshot({ omitBackground: true })
}

// https://learn.microsoft.com/en-us/previous-versions/ms997538(v=msdn.10): a list of the pictures, and then the pictures
async function save(name, svg, sizes) {
    const pictures = []
    for (const size of sizes) pictures.push(await draw(svg, size))
    const head = Buffer.alloc(6 + 16 * sizes.length)
    head.writeUInt16LE(1, 2)
    head.writeUInt16LE(sizes.length, 4)
    let place = head.length
    pictures.forEach((picture, index) => {
        const entry = 6 + 16 * index
        head.writeUInt8(sizes[index] % 256, entry)
        head.writeUInt8(sizes[index] % 256, entry + 1)
        head.writeUInt16LE(1, entry + 4)
        head.writeUInt16LE(32, entry + 6)
        head.writeUInt32LE(picture.length, entry + 8)
        head.writeUInt32LE(place, entry + 12)
        place += picture.length
    })
    writeFileSync(`${app}Windows/${name}.ico`, Buffer.concat([head, ...pictures]))
}

// On a Mac, the icon has a margin. On Windows, icons fill their place.
const icon = text("icon.svg").replace("0 0 1024 1024", "76 76 872 872")
await save("Doorman", icon, [16, 20, 24, 32, 40, 48, 64, 128, 256])

// For notifications
writeFileSync(`${app}Windows/Doorman.png`, await draw(icon, 128))

const door = text("Windows/taskbar.svg")
const warning = `<g stroke="none"><circle cx="12" cy="12" r="4" fill="#f5b400"/><path d="M11.45 9.6h1.1v3h-1.1zM11.45 13.3h1.1v1.1h-1.1z" fill="#1d1d1f"/></g></svg>`
for (const [taskbar, color] of [["dark", "#fff"], ["light", "#1d1d1f"]]) {
    const own = door.replaceAll("#fff", color)
    for (const [state, svg] of [
        ["on", own],
        ["only-apps", own.replace("</svg>", warning)],
        ["off", own.replace("viewBox", `opacity=".4" viewBox`)],
    ]) await save(`${state}-${taskbar}`, svg, [16, 20, 24, 28, 32, 40, 48, 64])
}
await browser.close()
