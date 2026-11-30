<script setup lang="ts">
import { useData } from "vitepress";
import { computed } from "vue";

const { page, frontmatter } = useData();

/**
 * Builds the breadcrumb, the small line above a page that says where it is
 * in the site: `<root> / <leaf>`, e.g. "reference / chapter 01".
 *
 * The first rule that fits wins:
 * 1. `crumb: false` in the page's frontmatter hides the breadcrumb.
 *    (Frontmatter is the settings block at the top of a page. See
 *    https://vitepress.dev/guide/frontmatter.)
 * 2. `crumb: "root / leaf"` in the frontmatter is used exactly as written.
 * 3. Book chapters (`reference/book/NN-*`) show "reference / chapter NN".
 * 4. Any other page shows its top-level section as the root and the last
 *    part of its path (dashes → spaces) as the leaf. The index page of a
 *    section gets no leaf.
 */
const crumb = computed(() => {
  const override = frontmatter.value.crumb;
  if (override === false) return null;
  if (typeof override === "string") {
    const [root, ...rest] = override.split("/").map((part: string) => part.trim());
    return { root, leaf: rest.join(" / ") || null };
  }

  const path = page.value.relativePath
    .replace(/(^|\/)(?:README|index)\.md$/, "$1")
    .replace(/\.md$/, "");
  const segments = path.split("/").filter(Boolean);
  if (segments.length === 0) return null;

  const root = segments[0];
  const chapter = path.match(/^reference\/book\/(\d+)-/);
  const appendix = path.match(/^reference\/book\/appendix-([a-z])-/);
  const leaf = chapter
    ? `chapter ${chapter[1]}`
    : appendix
      ? `appendix ${appendix[1]}`
      : segments.length > 1
        ? segments[segments.length - 1].replace(/-/g, " ")
        : "overview";
  return { root, leaf };
});
</script>

<template>
  <nav v-if="crumb" class="doc-crumb" aria-label="breadcrumb">
    <span class="crumb-root">{{ crumb.root }}</span>
    <template v-if="crumb.leaf">
      <span class="crumb-sep">/</span>
      <span class="crumb-leaf">{{ crumb.leaf }}</span>
    </template>
  </nav>
</template>
