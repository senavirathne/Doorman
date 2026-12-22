const main = document.querySelector("main")

// Each click loads the page again. This keeps the place in a profile's list.
const title = document.querySelector("h1")?.textContent
if (!location.hash) main.scrollTop = sessionStorage.getItem(title) ?? 0
addEventListener("pagehide", () => sessionStorage.setItem(title, main.scrollTop))

// The numbers go on counting while someone looks at them.
if ("live" in main.dataset) setInterval(async () => {
    if (document.hidden) return
    const text = await (await fetch(location)).text()
    const page = new DOMParser().parseFromString(text, "text/html")
    main.replaceChildren(...page.querySelector("main").childNodes)
}, 1000)
