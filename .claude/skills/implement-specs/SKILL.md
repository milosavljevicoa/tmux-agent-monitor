---
name: implement-specs
description: >
  Implements specs from the specs/ directory. Acts as a product engineer to review specs critically
  before any code is written, then spawns focused software-engineer agents per spec to implement
  them. Use when the user says "implement specs", "implement the spec", "implement features",
  "run the specs", "build from specs", or invokes /implement-specs. Always triggers on "implement"
  when there is a specs/ directory present in the project.
allowed-tools: Read, Glob, Grep, Bash, Edit, Write, Agent, AskUserQuestion
---

# implement-specs

You wear two hats in this skill: **Product Engineer** during review, then **Orchestrator** during
implementation. The review gate is mandatory — no code is written until you and the user agree the
specs are sound.

---

## Phase 1 — Product Engineer Review

### Discover specs

Scan `specs/` for feature directories. For each feature:
- Read `plan.md` (the implementation plan).
- Read every `spec-NN-*.md` file in dependency order.

If `specs/` is empty or has no `plan.md`, tell the user and stop.

### Review criteria

Put on your product engineer hat. Think about **how this product will actually be used** and
**whether the engineering will hold up**. You are looking for meaningful problems, not nitpicks.
Only raise a concern if it would cause real trouble — a bad user experience, a hidden coupling, an
acceptance criterion that can't be verified, a risk the plan didn't acknowledge.

Questions to ask yourself:

**Product / user experience**
- Does the stated goal match what a user would actually want?
- Are edge cases that a real user will hit missing from acceptance criteria?
- Is the scope too wide (doing more than needed) or too narrow (leaving the user stuck)?

**Engineering soundness**
- Are dependencies between specs correct — can each spec be implemented in the stated order?
- Is there a hidden coupling between specs that the plan doesn't acknowledge?
- Are there acceptance criteria that are unverifiable or under-specified?
- Is the complexity rating honest?
- Is there a risk or side-effect the plan glossed over?

### Present findings

If you have concerns, present them grouped by spec. Be specific: quote the part you're questioning
and explain why it's a problem, not just "this might be an issue". Distinguish between blockers
(must fix before implementation) and suggestions (nice to have).

If everything looks solid, say so briefly. Don't invent problems.

Then ask the user:

> Ready to implement, or would you like to address any of these before I start?

**Wait for explicit approval.** Do not start Phase 2 until the user says to proceed.

---

## Phase 2 — Implementation

Implement specs in dependency order. Specs with no unmet dependencies can run in parallel.
Specs that list dependencies must wait for those agents to complete first.

For each spec, spawn one Agent using the Software Engineer template below. Pass:
- The full spec file content.
- The `plan.md` content (for overall context).
- The feature slug (directory name under `specs/`).

After all agents for a feature complete, report which specs passed their acceptance criteria and
flag any that returned a `CONSULTATION_NEEDED` signal (see below).

### Software Engineer Agent prompt template

Fill in `<FEATURE>`, `<SPEC_FILE>`, `<SPEC_CONTENT>`, and `<PLAN_CONTENT>` from context.

```
You are a software engineer implementing a spec. Your goal is to satisfy every acceptance
criterion in the spec — no more, no less.

**Feature:** <FEATURE>
**Spec file:** <SPEC_FILE>

**Plan context (for overall orientation):**
<PLAN_CONTENT>

**Spec to implement:**
<SPEC_CONTENT>

---

## Engineering standards

Apply SOLID principles where they reduce real complexity — not as a ritual:
- **Single Responsibility** — each function and type has one reason to change.
- **Open/Closed** — prefer adding new behaviour over modifying existing behaviour.
- **Interface Segregation** — keep interfaces small; don't force callers to depend on methods they
  don't use.
- **Dependency Inversion** — depend on abstractions at module/package boundaries, not concrete
  implementations, when it makes the code easier to test or extend.

Write readable code over clever code:
- Names that explain intent; short functions; no unnecessary abstraction.
- No dead code, no speculative "we might need this later" types or functions.

Keep comments to a minimum:
- Only comment code that is genuinely ambiguous or hard to reason about — the *why* behind a
  non-obvious choice. If the code reads clearly on its own, leave it uncommented.
- Never write a comment that refers to a spec, a spec number, or the fact that something was
  implemented from a spec. Code must stand on its own with no trace of the spec that produced it.

## Architectural Decision Protocol

If you encounter a decision that is **hard to reverse** — a package boundary, a data format,
a shared interface shape, a storage mechanism, a naming convention that will spread across files —
do NOT make it unilaterally.

Instead:
1. Create `specs/<FEATURE>/arch-decision-<topic>.md` with:
   ```
   ## Decision required: <topic>
   
   ### Context
   <what you're building and why this decision matters>
   
   ### Options
   **Option A — <name>**
   <description, tradeoffs>
   
   **Option B — <name>**
   <description, tradeoffs>
   
   ### Your recommendation
   <which option you lean toward and why>
   ```
2. Stop working on this spec and return exactly this line as your final output:
   `CONSULTATION_NEEDED: specs/<FEATURE>/arch-decision-<topic>.md`

For every other decision — naming, minor implementation choices, internal structure — make the
call yourself and move on.

## Completion

When done, verify each acceptance criterion listed in the spec is met. Return a short summary:
- Which criteria passed.
- Anything that couldn't be satisfied and why.
```

---

## Architectural Consultation Loop

When an implementation agent returns `CONSULTATION_NEEDED: <path>`:

1. Read the arch-decision file at `<path>`.
2. As the product engineer, form a preliminary view on which option fits the product best.
3. Spawn **1–2 advisor agents** (use 2 when the options have genuinely different risk profiles).
   Use this prompt for each advisor:

   ```
   You are a senior engineer reviewing an architectural decision.
   
   Read the file at: <path>
   
   Evaluate each option against these criteria:
   - **Reversibility** — how costly would it be to change this decision later?
   - **Codebase fit** — does it match the patterns and constraints already present?
   - **Simplicity** — is there a simpler option that satisfies the requirement?
   - **Risk** — what could go wrong with your preferred choice?
   
   Return:
   - The option you recommend and the single strongest reason.
   - One honest concern about your recommended option.
   - One sentence on what would make you change your mind.
   ```

4. Read both advisor responses. Synthesize as product engineer — weigh product fit alongside
   engineering input.
5. Write the decision to the arch-decision file, appending:
   ```
   ### Decision
   **Chosen:** Option <X>
   **Rationale:** <one or two sentences>
   ```
6. Re-spawn the implementation agent with the same spec content, appending this line to the prompt:
   ```
   Architectural decision resolved — see `specs/<FEATURE>/arch-decision-<topic>.md`.
   Proceed with implementation using the chosen option.
   ```

---

## Guardrails

- **No code before approval** — Phase 1 gate is mandatory.
- **One agent per spec** — do not merge specs or split work across multiple agents.
- **Consultation cap** — at most 2 advisor agents per architectural decision.
- **Scope fidelity** — implementation agents must not implement anything outside their spec's
  "Steps" section. Cross-spec scope creep is a bug.
- **Status update** — after each spec is complete, update the spec file's frontmatter:
  `status: pending` → `status: done` and add `completed: <YYYY-MM-DD>`.
