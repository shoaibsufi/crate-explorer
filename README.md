# Crate Explorer

Crate Explorer shows an [RO-Crate](https://www.researchobject.org/ro-crate/) as a place in space
that you can fly through. It is written in Rust with the [Bevy](https://bevy.org) 3D engine.

![The sample crate](docs/overview.png)

- A **star** is a crate. The **planets** around it are datasets and folders, and the small bodies
  are files.
- A **bubble** is a crate inside a crate. You can fly into it, and into any crate inside that one.
- **Identifiers** are in the sky above: people, organisations, publications, licences, software,
  standards and so on, always in the same order. If two crates use the same ORCID, DOI or other
  URI, it is one point in the sky with lines to both.

## Get it running on a Mac

### Build it yourself

You need two things, once:

1. Apple's command line tools: `xcode-select --install`
2. Rust 1.97.1 or later, from <https://rustup.rs>

Then, in this folder:

```
bash build-mac.sh --open
```

This makes `dist/Crate Explorer.app` and starts it. The first build takes several minutes. You can
drag the app to your Applications folder.

### Let GitHub build it

Push this folder to a GitHub repository whose main branch is called `main`. The workflow in
`.github/workflows/mac.yml` runs the tests and builds an app for both Apple silicon and Intel Macs.
Open the run on the Actions tab and download `crate-explorer-mac` from the bottom of the page.
Pushing a tag such as `v0.1.0` also makes a release with the app attached.

An app built this way is not signed with an Apple developer account, so macOS will refuse to open it
the first time. Try to open it once, then go to System Settings, Privacy & Security, and choose Open
Anyway.

### Run it without making an app

Use `cargo run --release`. This is also the way to run it on Linux, where it was developed. You can add
a path to open:

```
cargo run --release -- ~/Downloads/my-crate.zip
```

## Open a crate

The app starts with a sample crate. To open your own, drag it onto the window or use the Open button.
It can be a folder, a ZIP file, or an `ro-crate-metadata.json` file.

If you open a folder or a ZIP file, the app also compares the metadata with the files. Files that are
described but not there are red. Files that are there but not described are grey.

Crates inside the crate are found in three ways: a folder with its own `ro-crate-metadata.json`, a ZIP
file whose name ends in `.crate.zip`, or a ZIP file that conforms to the RO-Crate profile.

A crate that is only mentioned by its address is shown as a small closed star with a button to open the
address in your browser. Files in a crate are never run or opened, only read.

The app fetches nothing from the web unless you open the WorkflowHub pane, described next.

## Find crates on WorkflowHub

Choose Find on WorkflowHub from the Open button, or press `W`, to search the public workflows on
[WorkflowHub](https://workflowhub.eu).

- Type words and press Return. You can narrow the list to one type of workflow or to a tag.
- You can also paste a WorkflowHub link or DOI into the search box.
- Click a workflow to read about it. Open crate downloads its RO-Crate and flies you into it. If there
  is more than one version, you can choose which.
- Downloaded lists the crates you have opened before. They open without the internet.

The pane shares its place with the developer view, so one of the two is open at a time. The search box
at the top of the window still searches only the crate that is open.

WorkflowHub is contacted when you open the pane, search, choose a workflow or download one. It is sent
your search and the number of the workflow, and nothing about you or your crates. There is no sign-in,
so workflows that are not public cannot be found. A crate larger than 500 MB is not downloaded.

Downloaded crates are kept in `~/Library/Application Support/Crate Explorer/WorkflowHub` on a Mac. You
can delete any of them there.

## Get around

| Do this | To |
| --- | --- |
| Click | select something and show its links |
| Double-click | fly to it, or into a crate |
| Scroll or pinch | zoom towards whatever is under the pointer, or back out through the things that hold it |
| Drag | turn the view |
| Esc | clear the connection, search or selection, then climb out one level |
| Backspace | climb out one level |
| `/` or Cmd F | search |
| `G` | gather the matches in front of you, or put them back |
| `C` | connect the selected thing to another one |
| Space | stop or start the movement |
| `L` | show or hide names |
| `I` | show or hide the details |
| `D` | show or hide the developer view |
| `W` | show or hide the WorkflowHub pane |
| `?` | help |
| Cmd O | open a crate folder |
| Cmd R | read the same crate again, after changing its files |

![Gathered matches](docs/gather.png)

**Gather** brings up to 60 matches out of their orbits and lines them up in front of you, best in the
middle, with a line from each back to where it lives. This works across crates inside crates.

**Connect** finds the shortest chain of links between any two things and writes it out, for example
from a results file to a person and on to their university.

## Developer view

![The developer view](docs/developer-view.png)

Press `D`, or the Developer view button, to see the `ro-crate-metadata.json` file as it is written,
beside the 3D view. It only reads the file and never changes it.

- Every `@id` in the text has the colour of the thing it stands for in the view.
- Select something in the view, and the text scrolls to the entity that describes it. That entity is
  marked, and so is every reference to it. Previous and Next step through the references.
- Point at a line in the text, and the thing it stands for lights up in the view. The bottom of the
  panel says what the line means. Click to select it. If you click a reference, the text goes to where
  that thing is described.
- When you connect two things, the references that join them are marked in the text.
- The strip on the right shows where the selection and any search matches are in the whole file.
- Each nested crate has a file of its own. The text follows you into a crate, and you can choose
  another crate's file from the list at the top.
- Some things in the view are not in the file: undescribed files, and folders that come from file paths.
  The panel says why. For an undescribed file it also shows which dataset should list it, and can copy a
  starting entity for you to add.

If a file is all on one line, line breaks are added in the panel to make it readable.

To change a crate, edit the file in a text editor and press Cmd R. The view reads the crate again and
stays where it was. If the JSON has a mistake in it, the app says which line it is on.

## Search

Plain words match names, identifiers, types, descriptions and property values. One spelling slip is
allowed in words of five letters or more. You can also narrow a search:

| Type | To find |
| --- | --- |
| `type:person` | things with this `@type` or kind |
| `ext:csv` | files with this ending |
| `size:>10mb`, `size:<1kb` | files above or below a size |
| `in:results` | everything inside a dataset or crate |
| `uses:mit` | everything that links to a match |
| `is:missing` | files that are described but not in the crate |
| `is:undescribed` | files that are in the crate but not described |
| `is:unlinked` | data that the root does not reach through `hasPart` |
| `is:shared` | identifiers used by more than one crate |
| `is:crate`, `is:dataset`, `is:file`, `is:identifier` | things of that sort |

Put more than one together to narrow it further: `type:person sofia`, or `ext:md in:analysis`.

## Where things go

- Files are placed by their path. If the metadata lists `a/b/one.csv` but has no dataset for `a/b`,
  the app shows the folder anyway and says that the metadata does not describe it.
- Six or more files from one web site are grouped together.
- Bigger files are drawn bigger, on a scale that keeps small ones visible.
- A dataset's surface is worked out from its `@id` and the type of file it holds most of, so it looks
  the same each time you open the crate.

## The code

| File | What it does |
| --- | --- |
| `src/model/source.rs` | reads folders and ZIP files, and refuses paths that leave the crate |
| `src/model/universe.rs` | turns crates into one list of linked things |
| `src/model/uri.rs` | recognises ORCIDs, DOIs, RORs and other identifiers |
| `src/model/raw.rs` | finds where each entity and reference is in the metadata file |
| `src/model/search.rs` | search |
| `src/layout.rs`, `src/sky.rs` | decide where everything goes |
| `src/camera.rs`, `src/input.rs` | movement, mouse, keyboard and opening files |
| `src/stage.rs`, `src/textures.rs` | the 3D objects and their surfaces |
| `src/hud.rs`, `src/palette.rs` | names, panels, search box and colours |
| `src/raw_view.rs` | the developer view |
| `src/model/hub.rs` | searches WorkflowHub and downloads crates |
| `src/hub_view.rs` | the WorkflowHub pane |

`cargo test` runs the tests. To check the reader against a folder of your own crates:

```
CRATES=/path/to/crates cargo test corpus -- --ignored --nocapture
```

To use another address instead of WorkflowHub, for example a test server, start the app with
`CRATE_EXPLORER_HUB` set to that address.

`tools/make_sample.py` writes the sample crate. The survey in it is invented. The fonts are Atkinson
Hyperlegible Next and Mono, under the SIL Open Font License in `assets/fonts/LICENSE`.

## Acknowledgements

Produced in conversation with Claude Opus 5.6 (Extra)
