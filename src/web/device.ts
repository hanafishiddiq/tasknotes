/** How this browser is named beside its edits (Settings › Overwritten), e.g. "Safari on iPhone". */
export function deviceName(agent: string, touchPoints: number): string {
  const browser = /Edg(e|A|iOS)?\//.test(agent) ? "Edge"
    : /Firefox\/|FxiOS\//.test(agent) ? "Firefox"
    : /SamsungBrowser\//.test(agent) ? "Samsung Internet"
    : /OPR\//.test(agent) ? "Opera"
    : /Chrome\/|CriOS\//.test(agent) ? "Chrome"
    : /Safari\//.test(agent) ? "Safari" : "Browser";
  const device = /iPhone/.test(agent) ? "iPhone"
    // An iPad says it is a Mac, but no Mac has a touch screen.
    : /iPad/.test(agent) || (/Macintosh/.test(agent) && touchPoints > 1) ? "iPad"
    : /Android/.test(agent) ? (/Mobile/.test(agent) ? "Android phone" : "Android tablet")
    : /Macintosh/.test(agent) ? "Mac"
    : /Windows/.test(agent) ? "Windows"
    : /CrOS/.test(agent) ? "Chromebook"
    : /Linux/.test(agent) ? "Linux" : null;
  return device ? `${browser} on ${device}` : browser;
}
