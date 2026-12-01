# Sindri

An AI agent that is a Unix filter and a terminal UI over one core. Most of these words exist
because an ordinary one would blur two things this project keeps apart.

## The run

**Launch**:
One opening of the front end: the session it holds, the boundary it enforces, and everything a run
is opened with. `/new` ends the conversation without ending the launch, and a batch run is a launch
of one prompt.
_Avoid_: Invocation, startup, instance, process

**Run**:
One invocation of the agent loop for one prompt, from the first request to a stop reason.
_Avoid_: Job, task, query, conversation

**Conversation**:
The prompts one launch has had answered, each beside the answer it got, and what the run joining
next is asked after: it outlives the run that filled it, `/new` empties it, and the launch that ends
takes it away. A queued prompt joins it at the turn it was asked, and a run that stopped on anything
but a final answer still joins with what it ended on — except one `/new` superseded, whose words
went with the conversation.
_Avoid_: Chat, thread, memory, context, history (that one is a run's own turns)

**Retained material**:
The words and work a conversation asks the model with again: each prompt once, every completed
turn’s assistant words, calls and matching results in order, not only its answer. It belongs to
the conversation, not to the displayed exchanges or the session’s record, and `/new` empties it.
_Avoid_: History (that one is a run’s own turns), exchange, transcript

**Native compacted window**:
The provider's returned continuation material after explicitly selected compaction,
bound to its endpoint, route, served model and storage policy. A standalone Responses
window is replayed whole; Anthropic compaction blocks remain complete and unchanged.
_Avoid_: Answer, client summary, continuation handle

**Continuation handle**:
A stored Responses response's identifier owned by its retained turn, bound to endpoint,
route, model and explicit storage policy. Opt-in continuation submits only new input;
local retained material remains available for recovery. Reset and generation ownership
apply to the handle as to its turn.
_Avoid_: Session ID, conversation ID, durable memory

**Exchange**:
The band's unit: the prompt wearing the sigil it was asked with, what the run did under it, and the
answer. That work is no row of the band while the run fills it — each thought, call, result and
answer it went past standing as its own row — and one row once it has ended, counting them in its
**Tally**. That row is the reader's to open, and a result inside an opened work keeps the fold of
its own.
_Avoid_: Pair, round, item, Activity, Trace, Log

**Prompt**:
The reader's own words a run was asked with: the first fact of the session's transcript, and what the
wire is asked last, after the turns that came before it. Words longer than a **Fold**'s head are the
reader's own to open, under a count of the rows it keeps back.
_Avoid_: Query, question, input

**Turn**:
One request to the model and the tool calls it asks for. Not a unit of progress, and no row of the
band: the record writes one for every turn the run took and the drawing leaves it out.
_Avoid_: Step, iteration, wave

**Tally**:
What a settled **Exchange**'s one row states of the work under it: its calls, the ones that
failed, the files they named, the time they took, and the bill its **Turns** spent — the input and
the output the record holds for each, in the numbers the **Rail** spells its own spend in. Its
facts are ranked, so a narrow band gives up the bill, then the time, then the files, and never a
count of calls or of failures. A record whose turns spent nothing states no bill, and a row relaid
at another width claims what it claimed.
_Avoid_: Count (that one is the **Fold**'s), spend (the **Rail**'s), stats, totals

**Witness**:
What a **Run**'s loop reports to: the phase it is in and the turn it is on as it goes, each finished
**Turn**, and the state the run settled on with its retained material and what its turns
spent, so the **Launch** writes the record with it and hands the front end the facts. The loop is the
run's own, so a launch and a test are driven by the same one.
_Avoid_: Listener, observer, callback, subscriber

**Answer**:
The text a run produces for stdout — the only thing on stdout in batch mode.
_Avoid_: Response, output, result

**Stop**:
The reason a run ended — `final`, `max_turns`, `budget`, `cancelled` or `error` — in its own word.
It is laid in the transcript where the run ended, and earns a row there where it says something the
answer above it does not: `cancelled`, `max_turns`, `budget` or an error, the error with one
redacted line of the run's words. The marker at the head of the newest answer settles on the same
word.
_Avoid_: Exit status, failure, termination, reason

**State**:
Whether a run is running or the stop it ended on, in one word: `running` while it is, and the stop's
own word once it ends. The rail's first row is the state — under the frame's marker while a run is
live, and in the colour that stop earns — and the card's stop rows say the same word beside the exit
it left.
_Avoid_: Status, phase, progress

**Refusal**:
Why no run could start — no credential, a sandbox that will not build, a config the schema refuses. A
run's refusal is drawn in the transcript as the entry a stop is drawn as, in the refusal's own words;
the prompt it was asked with is the reader's again, and the launch, its conversation and its queue
stand. One no frame could survive is a line on the reader's shell and the end of the launch.
_Avoid_: Error, failure, exit, abort

**Context window**:
How many tokens the model's window holds, when a reader names it in the config. No wire reports
one and nothing here guesses, so a run with none named has a size and no share of the window.
_Avoid_: Context limit, token budget, max context

**Status**:
The document a session publishes about its run: the phase, one redacted line of the run's own words,
the turn the run is on, and the workspace's name. The line is never the command, the prompt or the
answer, and the stop in a report is never the run's own claim about itself — that is **State**'s
alone. One is appended to `status.json` as the run goes and reported off the terminal too: the run says
the phase it is in and the turn it is on, and the launch writes that word and hands the front end the
same one, so the file and the terminal cannot disagree.
_Avoid_: Progress, notice, indicator

**Phase**:
One of the four facts a **Status** holds, in one of five words: `idle`, `working`, `done`, `blocked`
or `error`. The five are the document's words.
_Avoid_: Status, state, step

## Confinement

**Session temp**:
Per-session scratch mapped to `TMPDIR`, alive as long as the session, unseen by any other run.
_Avoid_: Tmpdir, scratch dir, work dir

**Ground**:
Where a run stands when it judges a target: the writable set, the session temp and the directory a
relative path is read from, held resolved and sorted. The frame asks the same ground before it draws
a path a call names as a way to the file, so a reader is never handed a target the run would refuse.
_Avoid_: Context, environment, base path, root

**Opener**:
What hands a judged target to the browser on this machine, as the one argv word the **Ground** allowed:
the front end supplies it, because the sandbox has no display and the core never spawns, and a front end
with no browser to hand a target to supplies none.
_Avoid_: Launcher, browser, spawner

**Handover**:
What the **Opener** did with a judged target, and so what the call settles on: `opened` when it exited 0,
`handed` when it was still running past its grace, and `failed` with the exit it left and one line of its
own words — a spawn alone is no opening.
_Avoid_: Result, answer, status, outcome

**Network isolation**:
A fact of the boundary, asked for in the config or in `SINDRI_NETWORK_ISOLATION` and off unless it is:
every command a run starts, and every process those commands start, has no network of its own — no route
out, no name resolved, only a loopback nothing answers on. It rides the boundary rather than the
enforcement, so the sealed handoff carries it into a child launch and nothing inside the sandbox
restates it. It narrows commands and everything they start, not the target a command hands to the
**Opener**, which still leaves by the machine's own way; and an unsafe launch is never isolated, so
nothing claims a network that is not confined.
_Avoid_: Offline, air-gapped, no-net, networkless, sandbox-off

## Words from the wire

**Wire**:
A provider dialect: `anthropic`, `openai`, `copilot`, and exactly those words.
_Avoid_: Provider, backend, API

**Endpoint**:
A wire at the address it is asked and on the route it serves: the one value a run and a listing are
both built from, so the names a listing serves are read from the endpoint a run asks.
_Avoid_: Provider, host, client

**Signing**:
The sign-in a wire that has no key of its own is asked with: the store the **Credential** is read
from, or the words saying why there is none. One value covers both, so a run and a listing cannot
disagree about whether there is a sign-in at all.
_Avoid_: Credential (that one is what a wire is asked with), token, account

**Credential**:
The credentials a wire is asked with: the key a config or the environment holds, the sign-in a wire
with no key of its own is read from, or nothing at all.
_Avoid_: Token, secret, API key, auth

**Served name**:
A model identifier read off the wire, never invented, kept beside the endpoint that produced it; one
the wire marks as an embedding is not offered, because a run cannot ask it for words.
_Avoid_: Model list, catalog, available models

**Route**:
Which endpoint an OpenAI-shaped wire serves — `chat` or `responses` — by the served name,
overridable per run.
_Avoid_: Endpoint, API, mode, protocol

## Sessions and skills

**Session**:
The directory one recorded conversation is kept in, named by its GUID: session document, transcript,
status documents, temp. A launch in the terminal holds one for as long as it holds a conversation, so
its record grows with every prompt and its temp goes when the launch ends; a batch run is one
conversation of one prompt, and so one session.
_Avoid_: Conversation, chat, history

**Recall**:
The reader's own prompts across launches, oldest first, kept in a file of its own beside the sessions:
verbatim, because they are what the reader wrote, and bounded by a cap, because a key walks them. A
prompt reaches it where a draft becomes one, so a slash command never does and a batch launch writes
none. It is neither a **Session**, whose record is what a run did and is redacted to be read as
evidence, nor a **Run**'s history, which is that run's own turns.
_Avoid_: History, prompt history, record, log

**Skill**:
A directory holding a `SKILL.md` whose instructions can be loaded by name, in one of three scopes;
a human-invocable skill can also be asked to act through its own slash command.
_Avoid_: Prompt, plugin, recipe, tool

**Loaded-skill set**:
The names of **Skills** whose instructions remain in force in the **Conversation**, in load order,
outliving the **Run** that loaded them; invoking one again is distinct from loading it again, and
`/new` empties the set.
_Avoid_: Conversation state, skill cache, loaded prompt

**Skill scope**:
Where a skill came from, lowest precedence first: `builtin`, `user`, `repo`.
_Avoid_: Source, origin, level

## The shape

**Core**:
The part of Sindri that makes every decision, and that has no terminal.
_Avoid_: Engine, library, backend

**Front end**:
A way of driving the core — the TUI or batch mode; owns no decision the core could make.
_Avoid_: UI, client, interface

**Sindri's face**:
The picture of Sindri the `sindri` binary carries beside the bundled font, measured from its own
header into a footprint and drawn over those cells — decoration, so a terminal that places no
picture is given no cells and no words for it. It stands over the top rows of the rail's column
where the frame has room, and nowhere else. A reader turns it off in the config, and a frame with it
off reserves no row.
_Avoid_: Logo, avatar, mascot, icon

**Band**:
A strip of rows the frame shares out — the **Transcript band**, the **Composer**'s, and the row
that says the frame stands off the tail — each drawn in the rows and the columns it was given and
never past them: a frame that draws a **Rail**'s column hands the **Transcript band** the columns
it leaves, and the **Composer**'s band the frame's whole width under it. The band a **Prompt** is
read on and the band its draft is typed on are one band, closing into the **Rail**'s tone on its
last row, its **Footer** there. What a band cannot hold it counts: a draft's rows past the
composer's ceiling, and a queue's prompts past the composer's rows under the draft. A fence it never
reflows, and the **Caret** is no cell of it. Every band draws its words inside the **Margin** and
never on its own edge, so the frame reads as one sheet of paper and not five.
_Avoid_: Region, pane, panel, viewport

**Rung**:
One of the surfaces a band is drawn on, held on the frame's one ramp: the well a transcript is read
in, the rail's tone beside it, and the band a **Prompt** is asked on, laid in that one order by
lightness so no two rungs sit closer than the design's step or further apart than its ceiling. The
edge ink a **Seam** is drawn in is no rung of it.
_Avoid_: Step, level, tier

**Transcript band**:
The band every other strip is taken out of — the **Composer**'s, which runs under the rail in every
column the frame has, and the row that says the frame stands off the tail — drawn in the columns
the **Rail** leaves it, because a ledger takes the frame's own columns down its right-hand edge and
a strip the band's last row. The **Transcript** is drawn in it with the row the reader stands at,
and the **Splash screen** until a prompt has been asked for. Its rows are measured two columns
short of the band, so no word of it runs into the column the frame's seam stands in.
_Avoid_: Main window, main view, content area, viewport, scrollback, well

**Rail**:
The column that carries the frame's facts: the frame's right-hand edge from its top row down to the
row the **Composer**'s head is drawn on where the width holds one, so the **Transcript band** keeps
the columns it leaves and the **Composer**'s band runs under it whole; and one row along the bottom
of the **Transcript band**, the **Composer**'s band under that, where it does not. Its blocks are
read from the top down, with the run's spend on the rows at its foot, and those rows air on a rail
that knows no spend. Its words open in the **Margin** on both edges: no block name and no label
stands on the rail's first column, and every value opens on the field its label is set in, so none
hangs on the frame's last one.
_Avoid_: Sidebar, side panel, gutter, fact bar

**Margin**:
The two columns every **Band** opens its words in and keeps at its right edge, whatever the band
holds: the **Transcript**'s prose past the gutter a row wears, the **Composer**'s head count, its
hints and the row that says the frame stands off the tail, and the **Rail**'s sections, its fields
and the values set in them. A gutter's glyph stands in the column before it and is no word of
the band, and the air a band keeps on its right is what stops a word on the frame's own edge — it
is where the **Transcript** band's **Thumb** stands, so the band says where the reader is without
covering a word it is read for.
_Avoid_: Seat, padding, indent (that one is the gutter a row opens with)

**Thumb**:
The mark a **Transcript** band draws while the reader stands off the tail, saying where the window
stands: the span of the band it fills and the row it opens on, both read from how much of the
transcript the band holds and how far back the reader is. It stands in the **Margin** at the band's
right edge, in that margin's first column, because the band's last column carries a cut mark and no
measured cell of the band may carry it; a frame at the tail draws none.
_Avoid_: Scrollbar, slider, handle, indicator, position bar

**Plate**:
The ground a **Prompt**'s words are read on: the **Transcript band** whole, from its first column to the
one before the **Seam**, so the words keep their **Measure** on two columns of padding at each end and
the **Thumb** and the cut mark stand on the padding at its foot. It is the band's own **Rung**, in the
cells and in the **Plane** lit over them, so the two cannot part.
_Avoid_: Card, panel, quote box, background strip

**Measure**:
The three facts the rows of a band are laid at: its width, the surface a picture in an answer is
measured against, and the **Ground** a call's path is judged against. Any one of the three moving drops
every row laid, and only the width moving is a reflow — a narrower band lays the same history out in
more rows, and that is no row landing.
_Avoid_: Layout, size, metrics, measurement

**Fold**:
An entry drawn as its head and one row counting the rows kept back, which the reader opens and folds
again: a call's closed row (and one diagnostic when it failed), a result's body and a **Prompt**'s
words under their heads, and the one row a settled **Exchange**'s work is drawn as. A fence of more
than twelve rows folds the same way, to its first eight rows, one row counting the rows it keeps back
and its last three; a fence still arriving is never folded, and neither is one whose picture drew, so
a fence that was never folded has no fold to open. The head and the count are the same shape and the
same words for every kind, and the count is a fact of the **Measure** the rows were last laid at — so
a width change re-lays it and never leaves a count that lies. A fold the reader opened is theirs,
held on the entry — a fence's by its own id, so two fences in one answer open and close apart — and
no reflow closes it. Folding hides rows from the reader's eyes and never from the clipboard: a fence
is copied whole whether it was opened or folded.
_Avoid_: Collapse, truncate, expand (that one is the other half), summary, preview
**Plane**:
A band's surface drawn as one image placed under its cells, so it is drawn at the pixels
of the cell rather than in whole cells: the image a frame holds against that band's **Shade**, and
makes only when the shade moves. Every pixel of it is the **Rung** the cell row it falls in is drawn
on with light added or taken away, never a blend of two rungs, and the light it carries is at most
the most its rung can take while every ink the palette spells keeps its floor on the lit pixel — at
the share its band names of that most, and a lamp a pixel reads rather than a row: none under the
transcript, whose well is one flat tone at every row whatever stands on it, and none under the
**Rail**, which is its own tone on every row and takes no light from the face that reads over it.
A band's joint is a light that goes the other way: a shadow at the joint and a hairline on the
band's own edge, at one weight on both axes. A submitted **Prompt** holds a bounded plane inside its
occupied footprint, with corners at its actual ends, a warm rim, upper-edge light and shallow
shadow. This decoration uses the prompt rung's proved lift, adds no rows, and leaves words and Fold
counts in native cells. A band plane covers the band's own columns and no column of the band beside
it, and a frame holds one image under each band, one under each **Instrument**, each by its own
identity, placed at one depth that a cell carrying a background still wins over. A terminal that
places no picture, or a band in a palette with no colour, is given none, and the band's own rows are
claimed from its shade.
_Avoid_: Ground (that one is where a run stands), backdrop, background, layer, blend

**Held**:
The pictures a terminal is keeping and the cells each of them stands on, recorded by the module
that keeps them, which answers what one pass of a frame adds, moves and gives back and every byte
the terminal is written for them: a picture is sent once under an identity of its own, put on the
cells it stands on now with no pixel of it travelling, and given back by that identity when the
frame no longer holds it. Each visible Prompt has its own identity, apart from band and answer
pictures; leaving view releases its placement and image data, so retained resources follow the
visible band. The terminal keeps no record of them — the bytes are written where the frame is
written — and holds only the file descriptors, the bracket a frame is opened and closed in, and the
order its writes stand in.
_Avoid_: State, cache, registry, scrollback

**Shade**:
What a band sits on — and, for an **Instrument**, the rows it is drawn under: the **Rung** each of
its rows is claimed in and the cell of it the frame's
**Seam** is drawn in — the transcript band on the well, the rail on its own tone on every row of it,
the composer's band drawn in the band a prompt is read on and closing into the rail's tone on its
last row; and the rail's first column and the composer's head row are the seam's — the column one
cell of the frame's edge ink on every row, the row read over the plane's pixels. It holds every fact
its **Plane** is drawn from and nothing else: for a bounded Prompt, its complete footprint and owning identity as well as
its rung, rim and light, and a bounded portion of that footprint, with the visible crop
inside that portion belonging only to Placement; the cell the plane
is drawn at, the light its band carries — the peak it spends of the proved lift and the rect that
light is a lamp around — and a frame holds each band's image against it, so a pass in which it
stands makes no image. A shade holds no placement: the cells it stands on are a **Placement**'s and
no fact of the shade, so one shade answers for a band that moved.
_Avoid_: Colour, tone, gradient, paint, style

**Placement**:
A **Shade** and the cells it stands on: the unit a terminal is told about in one push. It answers the
cells it claims and the **Seam**'s own cell, and a placement that moved is one whose shade is
unchanged and whose cells are not. Where no picture is placed no placement is handed, and the band's
own rows are claimed from its shade.
_Avoid_: Position, spot, coordinates, rect

**Seam**:
The one cell of the frame's pixels that parts two bands, on the axis that parts them,
drawn as a fall into the shadow at the joint that ends in a hairline lifted off the band it stands
on: the **Rail**'s first column down every row it claims, and the row that heads the **Composer**'s
band, across the frame. The two meet where they meet, and the rail's band runs to the composer's
head row and dies in it. The fall stands in the band's own **Plane**, and the rail's first column
is claimed in the edge ink on every row of its band whether a plane stands under it or not, the fall
drawn under that ink where one does, while the row that heads the composer's band is read over the
plane's pixels, because the count that row carries sits there. A palette that spells no colour rules
the seam in the dim ink instead, and a strip parts nothing and draws none.
_Avoid_: Border, divider, crease, gutter

**Instrument**:
A fact of the **Rail** drawn at the pixel under the row that states it, in a **Plane** of its own:
the context window's fill as a gauge, the spend's two figures as bars on the one scale the foot
holds, and, where the rail states a spend, the room it leaves between its last fact and its first
foot row as a quiet bezel. It shows a fact and never holds one — every number it draws is a cell
over it, so the number still copies — and its pixels are the rail's **Rung** with light added, in
the hue of the ink the fact is stated in and inside the most the palette proves, so no word of the
rail is washed out where an instrument stands under it. The image it is drawn from is a ladder of
the block's hundreds, so a share that moved is a placement the terminal already holds and sends no
pixel; it stands inside the **Margin** and on no bigger than the block it is drawn in, and a strip,
a terminal that places no picture and a palette that spells no colour are given the meters the frame
draws without one.
_Avoid_: Meter, gauge (that one is the window's), graph, chart, sparkline, widget

**Span**:
The big text a ledger-shaped **Rail** draws: the column it opens on in the row's own columns, the
glyphs it says, the ink it is inked in, and which of the rail's four it is — a fact's label, the
**State**'s word, a figure, the unit a figure is stated in. One recipe per kind turns a span into
the run a terminal sizes, so a change to a scale or a fraction is one edit, and nothing in **size**
knows the rail.
_Avoid_: Sized text, big text, scale, heading

**Footprint**:
The columns by rows a picture is fitted into under a ceiling: one scale on both axes, so the
picture's shape is kept — shrunk until it fits and never grown. A picture in an answer gives way on
its rows to the band it is read in, so a diagram never takes more rows than a band can hold.
_Avoid_: Dimensions, bounding box, image size

**Alert**:
A quote whose first line names a kind — `NOTE`, `TIP`, `IMPORTANT`, `WARNING` or `CAUTION` — and
that draws that kind as a label: the name on a row of its own, in a colour of its own, with the
quote's words under it in the same column. A quote whose first line names no kind is a quote and
nothing more, marker-like words and all.
_Avoid_: Callout, admonition, banner, badge, note (that one is a kind)

**Source**:
The words a fence was written with, line for line, kept beside the rows the frame draws them as.
Source keeps the line breaks and indentation the fence was written with, where the cells are what
the band made of it. A fence's tag row is no line of its source.
_Avoid_: Body, content, raw text

**Spine**:
The one column a **Prompt**'s rows are quoted by: an accent bar down their left edge, with the
prompt's sigil standing in the column beside it, so its words begin where an answer's prose does. Every
row a prompt's words occupy carries it, the draft being typed as the prompt it was asked with, and no
row of an answer, a call, a result or a stop does.
_Avoid_: Bar, quote mark, guide

**Mark**:
A glyph the **Transcript band** is read by, with the ink it is drawn in and the words that say what
it means: the **Spine** and the sigil a **Prompt** opens on, the lane bar its work is set in, the
bar a fence and a quote stand beside, the mark a **Fence**'s tag row ends in saying the fence is
copied whole, the count a **Call** keeps back in one glyph and its number, the glyphs a **Call**
settled, still running or failed wears, the mark a row the band cuts wears in its last column, the
mark a failed **Call** stands in the gutter of every row it holds — and a settled **Exchange**'s one
row wears where its **Tally** counts a failure — so a run's failures are found by scrolling and not
by reading, the pulse of a run still writing, and the thumb that says where the window stands in the
run. The table of them is declared beside the glyphs the drawing uses and drawn on the `?` screen
under the keys, so a mark cannot be drawn without being named there, and a reader learns the band's
grammar once and reads any run. A mark is a glyph and its words in a terminal that spells no colour,
and never the ink alone.
_Avoid_: Glyph, icon, symbol, legend

**Composer**:
The draft a reader types: its words, the place the next glyph lands among them, the scroll they are
read through, and the columns a frame has measured for them. The columns are measured before the
band is placed, so a draft wraps at the width it is drawn at.
_Avoid_: Text box, input box, editor, entry field

**Bill**:
What one draft would send, counted: the files its words name in the workspace, and the command it
opens with. A draft that names no file and opens with no command bills nothing.
_Avoid_: Count, tally (that one is a settled **Exchange**'s), stats

**Draft count**:
The **Bill**, drawn on the far edge of the **Composer**'s head row, hanging in the **Margin** and
never on the frame's last column: `1 file`, `2 files`,
`1 command`, and no span at all for a draft billing nothing. It is a count of the draft and never of
the run's facts, it follows every edit, and a frame too narrow for the whole of it draws none of it —
the head keeps the row.
_Avoid_: Tokens, stats, progress

**Layout**:
Where one pass put each part of the frame: the bands it shared the rows into, the columns each was
given, beside a rail or across the frame's whole width, and the body a card was given when one was
drawn. A press is read off it rather than laid out a second time, so the frame a reader was shown
is the frame a press is answered from.
_Avoid_: Geometry, arrangement, tiling, regions

**Footer**:
The last row of the **Composer**'s band: the hints of what a key does that this frame can honour,
most valuable first, each giving up its tail as the row narrows, and a key the frame cannot answer
not named at all. It spans the **Composer**'s columns, the frame's own from edge to edge, so no
seam beside the ledger is no column of the band, so no hint is given up to it, and its hints open in
the **Margin**. An idle draft names
sending, the commands, the files and the keys; a run in flight names cancelling and never sending;
and a queue behind the draft is counted where the key that recalls one stands.
_Avoid_: Status bar, help line, key bar

**Card**:
The frame a body of rows is drawn on: a rounded border carrying the name of what it shows in its top
row and the key that leaves in its bottom, at most seventy-two columns wide and as tall as the rows
the body holds, centred — a body taller than the frame is capped, and the card counts the rows it
keeps back — and under fifty columns the whole frame with its title row and no border.
_Avoid_: Modal, dialog, popup, overlay, sheet

**List**:
The shape a card's rows share: the query they answer at the head, the one line they say in place of
their rows, and one row per item with the row a reader is on marked — filled down the band the card
hands it and cut at its frame's edge. A card that shows one names its own rows, its own mark and
its own line, so the list knows neither files nor served names.
_Avoid_: Table, menu, picker (that one is the Path picker)

**Path picker**:
The card `@` opens: the workspace's files as `git` reads them, ranked by how the query sits in one —
a name it starts, a name it holds, a path it holds — and nearest first within a rank. The card draws
the first eight as the file's name with the directory it sits in set quieter beside it, and one row
under them saying which matches it shows and how many the query left.
_Avoid_: File browser, autocomplete, fuzzy finder, file search

**Commands card**:
The card a draft beginning with a slash draws: every command with the one line saying what it does,
ranked by how the word sits in a name — a name it starts, then a name it holds — the row the draft's
word names marked. At most eight matches are visible; `Up`, `Down` and `Shift+Tab`
traverse all matches, keeping the marked row visible and updating the displayed range.
`Esc` closes it and keeps the words, a word no command holds is a draft again,
`Tab` completes the selected name without acting. Selecting a skill with `Tab` or
`Enter` closes the card and leaves its request editable; a later `Enter` invokes it.
For built-in commands, `Enter` acts and `Tab` leaves the card open.
_Avoid_: Palette, slash menu, command list, autocomplete

**Model card**:
The card `/model` opens: every name the wire served, ranked by how the query sits in one, with the
one line each name says beside it and the row on the mark the name `Enter` takes. At most eight
served names are visible; `Up` and `Down` traverse all of them, keeping the marked row visible and
updating the displayed range. `Esc` closes it and keeps the screen's name unchosen.
_Avoid_: Model picker, model list, model menu, model switcher

**Splash screen**:
The frame a launch opens on: the wordmark, one line saying what the product is, and three commands
with the line that explains each, set as one block and centred in the **Transcript band**, with the
rail of the facts the launch already holds beside it and nothing over it. A frame too narrow for a
rail's column is drawn with no rail. One paint pass, and never again.
_Avoid_: Front door, welcome screen, landing page, boot animation

**Key protocol**:
What a launch asks of its terminal when it takes the screen, so a key that names no glyph arrives as
a report of itself rather than as a byte: `Shift+Enter` breaks a line where `Enter` sends one. It is
pushed on the terminal's own stack and popped first on every way out, and a terminal that speaks none
is handed the same frame and the same keys.
_Avoid_: Keyboard enhancement, CSI u, key encoding

**Pointer**:
The wheel's notch and the cells a press, drag or release landed on. A launch asks whether its terminal reports one on
taking the screen, and a terminal nobody can vouch for gets a frame that takes none. Where it is
taken, one notch moves the transcript, a press on a card's row chooses it and sends the key it hangs
from, and a press on no row of a card is no act. A drag in the transcript selects its visible words,
copied to the clipboard on release; a click on a fold opens or closes it.
A pointer is never drawn into a cell.
_Avoid_: Mouse, cursor (that one is the Caret), hover

**Notch**:
The wheel's turn, and how far it moves the **Transcript**: three rows, where a page key moves a band
of them.
_Avoid_: Tick, detent, scroll unit

**Caret**:
The terminal's own cursor, and never a cell of a frame: placed in the cell the draft waits in
wherever a reader can type there, and in the query row of a card that draws one, past the last glyph
typed at it, kept to the card body's last column where the query is cut. A card that draws no query
row places none, and no answer or prompt carries one. Its shape, colour and blink are the reader's
own.
_Avoid_: Block (a caret is no cell), insertion point

**Terminal capabilities**:
What the terminal a frame draws on can do — whether it places pictures, the colours it holds,
whether it reports a **Pointer**, and whether this window is the one being read. Probed once before
the first frame and handed to the frame whole, the focus asked for as the screen is taken and given
up on the way out — save the cell, which every pass reads again off the kernel's own report of the
window's pixels, so a window that crossed to another scale draws what it holds at the new one. A terminal that reports nothing is drawn as one that reports everything, less
what it lacks.
_Avoid_: Terminal features, environment, detection, caps

**Frame facts**:
The workspace and its ground, the home the skills are read from, the served name, the run's record
and state, the marker at the head of the answer, and the focus the terminal reported, gathered as
one value and handed to the frame whole. The value is also which frame is drawn: the **Splash
screen** until a prompt has been asked for, holding what the launch already knows and no run's fact,
and that run's frame from the prompt on.
_Avoid_: View model, props, session state, context

**Transcript**:
The record a frame draws — the entries a launch has written — with the row the reader stands at in
it, drawn in the **Transcript band**. One of the three values a frame is built from, beside
**Terminal capabilities** and the **Frame facts** it draws: a launch hands over the tail, every
entry the record writes after it is handed with those facts and drawn once, and a reader moves the
row.
_Avoid_: Log, scrollback, history (that one is a run's own turns)
