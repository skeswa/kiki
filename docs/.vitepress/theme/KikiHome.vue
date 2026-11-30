<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { withBase } from "vitepress";

type ThreadState = {
  command: string;
  note: string;
  payment: string;
  tests: string;
  bug: string;
  active: "payment" | "tests" | "bug";
};

const states: ThreadState[] = [
  {
    command: "kk new payment-refactor",
    note: "a thread: workspace + terminal group + agent",
    payment: "● working",
    tests: "queued",
    bug: "queued",
    active: "payment",
  },
  {
    command: "kk new bug-investigation",
    note: "a second line of work, with its own files",
    payment: "● working",
    tests: "queued",
    bug: "● working",
    active: "bug",
  },
  {
    command: "kk new add-tests --base payment-refactor",
    note: "a child starts from its parent's finished work",
    payment: "● working",
    tests: "● working",
    bug: "● working",
    active: "tests",
  },
  {
    command: "# payment-refactor finishes a revision",
    note: "kiki waits for a safe moment in add-tests",
    payment: "✓ done",
    tests: "↻ updating",
    bug: "● working",
    active: "tests",
  },
];

const principles = [
  [
    "01",
    "keep using your tools",
    "Keep using jj, gh, and Rex as you always have. kiki notices what changed; it does not wrap them.",
  ],
  [
    "02",
    "never lose an edit",
    "kiki must save an agent's edits before it moves files, then check that every byte is still there.",
  ],
  [
    "03",
    "no screen required",
    "Every action in the text interface (TUI) is also a command. Agents keep working with no window open.",
  ],
  [
    "04",
    "never guess",
    "When kiki cannot tell what is safe, it waits, shows the problem, and lists the choices.",
  ],
  [
    "05",
    "autonomous, with limits",
    "Agents may start and close their own helpers. A cap limits how many run, and some actions are only yours.",
  ],
  [
    "06",
    "nothing sent by default",
    "kiki pushes code or opens a pull request only where you turned that on. It has no login of its own.",
  ],
];

const roadmap = [
  [
    "v1",
    "one developer, one Mac",
    "Start threads, update stacked work safely, let agents split up a job, land the result, and clean up.",
  ],
  [
    "next",
    "more places to run",
    "Servers with no login, Linux, kiki's own terminal client, and viewing over SSH.",
  ],
  [
    "later",
    "more ways to work",
    "Remote access, policy rules, conversation search, drafted descriptions, and MCP (a way for agents to use tools).",
  ],
  ["no", "not planned", "Windows, and sandboxing agents."],
];

const step = ref(0);
let timer: ReturnType<typeof setInterval> | undefined;

onMounted(() => {
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  timer = setInterval(() => {
    step.value = (step.value + 1) % states.length;
  }, 2800);
});

onBeforeUnmount(() => clearInterval(timer));
</script>

<template>
  <main class="kiki-home">
    <section class="home-hero" aria-labelledby="hero-title">
      <p class="eyebrow">// a coordinator for coding agents</p>
      <h1 id="hero-title">
        Multi-threaded coding<br />with AI agents,<br />
        <SlotCycle
          :phrases="[
            'in separate workspaces.',
            'with linked threads.',
            'with safe updates.',
            'in parallel.',
          ]"
        />
      </h1>
      <p class="hero-deck">
        One workflow for several pieces of code and several agents at once. kiki ties
        <a href="https://github.com/jj-vcs/jj">jujutsu (jj)</a>,
        <a href="https://www.superlogical.com/rex/docs/installation">Rex</a>, and agent harnesses
        (the programs that run coding agents) together behind a single command: <strong>kk</strong>.
      </p>
      <div class="hero-actions">
        <a class="button primary" :href="withBase('/reference/')">read the reference →</a>
        <a class="button secondary" href="https://github.com/skeswa/kiki">github ↗</a>
        <code>$ kk new auth-refactor<i aria-hidden="true" /></code>
      </div>
    </section>

    <dl class="fact-strip" aria-label="Project facts">
      <div>
        <dt>vcs</dt>
        <dd>jujutsu (jj)</dd>
      </div>
      <div>
        <dt>harness</dt>
        <dd>
          <SlotCycle :phrases="['Claude Code', 'Codex']" :interval="3000" />
        </dd>
      </div>
      <div>
        <dt>license</dt>
        <dd>MIT</dd>
      </div>
      <div>
        <dt>status</dt>
        <dd class="status">
          <SlotCycle
            :phrases="['pre-alpha · spec phase', 'implementation: not begun', 'feedback wanted']"
            :interval="3400"
          />
        </dd>
      </div>
    </dl>

    <section class="ledger-row problem-row" aria-labelledby="problem-title">
      <header><p id="problem-title" class="eyebrow">01 / the problem</p></header>
      <div class="row-copy">
        <p class="lead">
          Several agents can work at once, but you still have to track their workspaces, terminals,
          and revision chains. Switching tasks means finding where each agent left off.
        </p>
        <p>
          A refactor may have separate tasks for tests and callers. When the shared code changes,
          those tasks need updated files and an explanation of what moved. Kiki is designed to track
          what depends on what and to make those updates.
        </p>
        <p>The design is written. Implementation has not started.</p>
      </div>
    </section>

    <section class="ledger-row thread-row" aria-labelledby="thread-title">
      <header>
        <p id="thread-title" class="eyebrow">02 / the thread</p>
        <p>
          A named line of work with a chain of jj revisions, a workspace (its own files), a terminal
          group (its own terminals), and an agent. Each thread edits its own files and can follow a
          parent thread.
        </p>
      </header>
      <div class="thread-demo">
        <p class="demo-command">
          <span>$</span> {{ states[step].command }}<i aria-hidden="true" />
        </p>
        <div class="trunk"><i /> <strong>main</strong> <span>trunk</span></div>
        <div class="trunk-line" />
        <div class="thread-cards">
          <div class="thread-stack">
            <article :class="{ active: states[step].active === 'payment' }">
              <div>
                <strong>payment-refactor</strong><span>{{ states[step].payment }}</span>
              </div>
              <small>agent A · jj workspace · terminal</small>
            </article>
            <div class="follow-line"><span>follows · update files + tell the agent</span></div>
            <article
              class="test-card"
              :class="{
                active: states[step].active === 'tests',
                reconciling: states[step].tests.includes('↻'),
              }"
            >
              <div>
                <strong>add-tests</strong><span>{{ states[step].tests }}</span>
              </div>
              <small>agent B · jj workspace · terminal</small>
            </article>
          </div>
          <article :class="{ active: states[step].active === 'bug' }">
            <div>
              <strong>bug-investigation</strong><span>{{ states[step].bug }}</span>
            </div>
            <small>agent C · jj workspace · terminal</small>
          </article>
        </div>
        <p class="demo-note">// {{ states[step].note }}</p>
        <p class="thread-explainer">
          A child thread follows its parent’s finished revisions, never half-written work. kiki
          waits for a <strong>safe moment</strong>, between an agent’s steps, before it updates the
          child’s files and gives the agent a short note. It saves every edit first. If a thread’s
          history has an odd shape, kiki stops and shows why.
        </p>
      </div>
    </section>

    <section class="ledger-row" aria-labelledby="example-title">
      <header>
        <p id="example-title" class="eyebrow">03 / worked example</p>
        <p>Create two related threads, inspect them, switch to one, and close it.</p>
      </header>
      <div class="terminal" aria-label="Example kiki terminal session">
        <span># opt a repository in</span>
        <code><i>$</i> kk init</code>
        <span># start a thread, then a child on top of it</span>
        <code><i>$</i> kk new auth-refactor</code>
        <code><i>$</i> kk new add-tests --base auth-refactor</code>
        <code><i>$</i> kk ls</code>
        <b>&nbsp;&nbsp;working&nbsp;&nbsp;auth-refactor&nbsp;&nbsp;main&nbsp;&nbsp;claude-code</b>
        <b
          >&nbsp;&nbsp;working&nbsp;&nbsp;add-tests&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;auth-refactor&nbsp;&nbsp;codex</b
        >
        <code><i>$</i> kk switch auth-refactor</code>
        <code><i>$</i> kk close add-tests --fold <span># its work joins auth-refactor</span></code>
      </div>
    </section>

    <section class="ledger-row" aria-labelledby="principles-title">
      <header>
        <p id="principles-title" class="eyebrow">04 / principles, explicit</p>
        <p>These rules guide the implementation.</p>
      </header>
      <div class="principle-grid">
        <article v-for="principle in principles" :key="principle[0]">
          <h2>
            <span>{{ principle[0] }}</span> {{ principle[1] }}
          </h2>
          <p>{{ principle[2] }}</p>
        </article>
      </div>
    </section>

    <section id="roadmap" class="ledger-row" aria-labelledby="roadmap-title">
      <header>
        <p id="roadmap-title" class="eyebrow">05 / roadmap</p>
        <p>The Orientation chapter defines what v1 includes.</p>
      </header>
      <div class="roadmap-list">
        <article v-for="item in roadmap" :key="item[0]">
          <strong>{{ item[0] }}</strong
          ><b>{{ item[1] }}</b>
          <p>{{ item[2] }}</p>
        </article>
      </div>
    </section>

    <section class="closing-grid">
      <div>
        <p class="eyebrow">on the name</p>
        <p>
          <strong>kk</strong> sits beside <strong>jj</strong> on the keyboard’s home row. The names
          reflect how the tools work together. A kiki is a gathering, which fits a project about
          several agents and a person working together. 💅🏾
        </p>
      </div>
      <div>
        <p class="closing-lead">
          Implementation has not started. Feedback can still change the design.
        </p>
        <div class="hero-actions">
          <a class="button primary" :href="withBase('/reference/')">read the book →</a>
          <a class="button secondary" href="https://github.com/skeswa/kiki/issues"
            >file an issue ↗</a
          >
        </div>
      </div>
    </section>

    <footer class="home-footer">
      <span>MIT © 2026 Sandile Keswa</span>
      <span>for jj · Rex · agent harnesses</span>
    </footer>
  </main>
</template>
