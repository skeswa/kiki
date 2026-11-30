import type { DefaultTheme } from "vitepress";

/**
 * Shows a chapter number in dim text before its title, in the sidebar and
 * in the previous/next links. The space between them matters where the tags
 * are dropped, such as in screen readers and search. It keeps the
 * [accessible name](https://developer.mozilla.org/en-US/docs/Glossary/Accessible_name)
 * (the label those tools read) as "01 orientation" and not "01orientation".
 */
const ch = (no: string, title: string) => `<span class="ch-no">${no}</span> ${title}`;

/**
 * Each sidebar is chosen by the start of the page's path. A later section
 * outside the book, such as a guide under /guide/, can have its own sidebar
 * without changing this one. Pages without a number skip ch().
 *
 * The whole book sits under one "the reference" heading. This shows that
 * every part (coordination core, surfaces, implementation, appendices)
 * belongs to the reference and is not a separate section beside it.
 */
const referenceSidebar: DefaultTheme.SidebarItem[] = [
  {
    text: "the reference",
    link: "/reference/",
    items: [
      {
        text: "start here",
        items: [
          { text: ch("00", "abstract"), link: "/reference/book/00-abstract" },
          { text: ch("01", "orientation"), link: "/reference/book/01-orientation" },
        ],
      },
      {
        text: "coordination core",
        items: [
          { text: ch("02", "invariants"), link: "/reference/book/02-invariants" },
          { text: ch("03", "threads"), link: "/reference/book/03-threads" },
          { text: ch("04", "authority"), link: "/reference/book/04-authority" },
          { text: ch("05", "cascade"), link: "/reference/book/05-cascade" },
          { text: ch("06", "transcript"), link: "/reference/book/06-transcript" },
          { text: ch("07", "publishing"), link: "/reference/book/07-publishing" },
          { text: ch("08", "metadata evolution"), link: "/reference/book/08-metadata" },
        ],
      },
      {
        text: "surfaces",
        items: [
          { text: ch("09", "commands"), link: "/reference/book/09-commands" },
          { text: ch("10", "interface"), link: "/reference/book/10-interface/" },
          { text: ch("11", "configuration"), link: "/reference/book/11-configuration" },
          { text: ch("12", "observability"), link: "/reference/book/12-observability" },
        ],
      },
      {
        text: "implementation",
        collapsed: true,
        items: [
          { text: ch("13", "architecture"), link: "/reference/book/13-architecture/" },
          { text: ch("14", "testing"), link: "/reference/book/14-testing" },
          { text: ch("15", "build sequencing"), link: "/reference/book/15-build-sequencing" },
          { text: ch("16", "roadmap"), link: "/reference/book/16-roadmap" },
          { text: ch("17", "decisions"), link: "/reference/book/17-decisions/" },
        ],
      },
      {
        text: "appendices",
        collapsed: true,
        items: [
          { text: ch("A", "glossary"), link: "/reference/book/appendix-a-glossary" },
          { text: ch("B", "user stories"), link: "/reference/book/appendix-b-user-stories" },
          { text: ch("C", "naming"), link: "/reference/book/appendix-c-naming" },
        ],
      },
    ],
  },
];

export const sidebar: DefaultTheme.Sidebar = {
  "/reference/": referenceSidebar,
};
