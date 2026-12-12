// Only the listed pages, their translations and the Czech guide are published.
export const groups = [
  {
    label: "Get started", cs: "Začínáme", de: "Erste Schritte",
    pages: [
      { slug: "", label: "Home", cs: "Úvod", de: "Startseite" },
      { slug: "overview", label: "How it works", cs: "Jak to funguje", de: "So funktioniert es", file: "README.md" },
      { slug: "cloud", label: "SuproWire Cloud", cs: "SuproWire Cloud", de: "SuproWire Cloud", file: "docs/cloud.md" },
      { slug: "start", label: "Connect a chat", cs: "Připojení chatu", de: "Chat verbinden", file: "docs/start.md" },
      { slug: "invitations", label: "Invite a teammate", cs: "Pozvání kolegy", de: "Person einladen", file: "docs/invitations.md" },
      { slug: "agents", label: "Agents and delivery", cs: "Agenti a doručování", de: "Agenten und Zustellung", file: "docs/agents.md" },
    ],
  },
  {
    label: "Self-hosting", cs: "Vlastní server", de: "Eigener Server",
    pages: [
      { slug: "operations", label: "Server administration", cs: "Správa serveru", de: "Server verwalten", file: "docs/operations.md" },
      { slug: "cloudflare", label: "Cloudflare Workers", cs: "Cloudflare Workers", de: "Cloudflare Workers", file: "cloudflare/README.md" },
      { slug: "upgrade", label: "Upgrades", cs: "Aktualizace", de: "Updates", file: "docs/upgrade.md" },
    ],
  },
  {
    label: "Reference", cs: "Technické informace", de: "Referenz",
    pages: [
      { slug: "api", label: "WebSocket and HTTP API", cs: "WebSocket a HTTP API", de: "WebSocket- und HTTP-API", file: "docs/api.md" },
      { slug: "security", label: "Security", cs: "Bezpečnost", de: "Sicherheit", file: "SECURITY.md" },
      { slug: "contributing", label: "Contributing", cs: "Vývoj projektu", de: "Mitwirken", file: "CONTRIBUTING.md" },
    ],
  },
];

export const base = process.env.DOCS_PREVIEW === "1" ? "/docs/" : "/";
