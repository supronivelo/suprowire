// Only the listed pages are published. Pages with `translated` also have
// Czech and German sources in translations/. The others fall back to English.
export const groups = [
  {
    label: "Get started", cs: "Začínáme", de: "Erste Schritte",
    pages: [
      { slug: "", label: "Home", cs: "Úvod", de: "Startseite" },
      { slug: "quickstart", label: "Quickstart", cs: "Rychlý start", de: "Schnellstart", file: "docs/quickstart.md", translated: true },
      { slug: "concepts", label: "Concepts", cs: "Pojmy", de: "Begriffe", file: "docs/concepts.md" },
      { slug: "self-host", label: "Self-host", cs: "Vlastní server", de: "Eigener Server", file: "docs/self-host.md" },
    ],
  },
  {
    label: "Reference", cs: "Technické informace", de: "Referenz",
    pages: [
      { slug: "security", label: "Security", cs: "Bezpečnost", de: "Sicherheit", file: "SECURITY.md" },
      { slug: "protocol", label: "Protocol", cs: "Protokol", de: "Protokoll", file: "docs/protocol.md" },
      { slug: "upgrade", label: "Upgrade to 3.0", cs: "Přechod na 3.0", de: "Upgrade auf 3.0", file: "docs/upgrade.md" },
    ],
  },
];

export const base = process.env.DOCS_PREVIEW === "1" ? "/docs/" : "/";
