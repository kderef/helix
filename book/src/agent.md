## Agent

The agent is a pane beside the editor to talk to a coding agent, over the [Agent Client Protocol](https://agentclientprotocol.com) (ACP). Claude and [opencode](https://opencode.ai) were tried so far, and you can [switch between them](#switching-agents).

### Setup

Install the [adapter for Claude](https://github.com/agentclientprotocol/claude-agent-acp), which needs Node.js:

```sh
npm install -g @agentclientprotocol/claude-agent-acp
```

It uses the login of Claude Code. If you aren't logged in yet, run `claude` in a terminal once. To start the adapter in another way, set `command` in the [`[editor.agent]`](./editor.md#editoragent-section) section.

The agent can run what a project sets up for it, like hooks in `.claude/settings.json`. That's why it only starts in a [trusted workspace](./workspace-trust.md). Run `:workspace-trust` to trust it.

### Writing messages

`Space-i` `i` opens the pane, and hides it again. The agent goes on while it's hidden. `Ctrl-w` `i` goes to the message from anywhere. The conversation is at the top, and the message below it. To resize or move the pane, see [Resizing and moving windows](./keymap.md#resizing-and-moving-windows).

The message is a normal buffer with all modes. `Enter` sends it in insert mode, and `Ctrl-j` starts a new line. Set `enter-sends = false` if `Enter` should start a new line instead. `Enter` in normal mode and `:w` always send it. `u` gets a message back that was sent.

Typing `@` completes the files and directories of the project, by any part of their path. `@src/main.rs` in a message mentions a file, and `@src/main.rs#L3-7` lines of it. `Space-i` `a` adds such a mention for the selected lines, or for the whole file if nothing is selected. Paths with spaces aren't recognized.

The agent reads files from the disk, so save them first. There is a message if there are buffers with unsaved changes. Mentioned lines and mentioned files with unsaved changes are sent like they are in the buffer.

Typing `/` at the start completes the commands of the agent, such as `/compact`, and the ones for its settings. Elsewhere in a message, only the commands of the agent are completed. They are a part of the text there, and it's up to the agent what it does with them. `/clear` starts a new conversation, and `/resume` opens an [earlier one](#threads).

`Enter` accepts the completion at the top, or the one picked with `Tab`. If the command is already complete, it sends the message.

### Settings and context

The statusline of the message shows the mode, how much of the context window is used, and the model. The context appears once the agent has answered. For Claude, `/context` shows what it is made of.

There are several ways to change a setting:

- `/mode`, `/model`, `/effort` and the like in the message. With a value, such as `/mode plan`, it's changed right away, otherwise a picker opens. The values are completed too.
- `Shift-Tab` in the message goes to the next mode. It leaves out `Bypass permissions`.
- `Space-i` `o` opens a picker with the values of all settings.

These last for the conversation. To have them in each new one, set `options` in the [`[editor.agent]`](./editor.md#editoragent-section) section, such as `options = { mode = "plan", model = "opus" }`.

### Permissions

When the agent needs permission for something, it shows in the conversation what it wants to do. `Enter` in normal mode opens the possible answers, and the number before an answer picks it. `Space-i` `p` does the same from anywhere.

Which things it asks for depends on its mode. The mode is one of its [settings](#settings-and-context). Modes like `Bypass permissions` don't ask for anything.

### The conversation

The conversation is a buffer that can't be edited. Movements, selections, search and yanking work like anywhere else, and `i` goes back to the message. `Enter` on a tool call opens the file that it's about. While the cursor is at the end, the pane follows what the agent writes.

`…` is a tool call that is running, `?` one that needs permission, `✓` is done, `✗` failed or wasn't allowed, and `-` was stopped.

When the agent changes a file that is open, the buffer is reloaded, and `u` undoes the change. Buffers with unsaved changes stay as they are, and there is a message about it.

### Threads

`Space-i` `t` or `/resume` lists the earlier conversations, which are called threads. Type to search their titles, and press `Enter` to show a thread and continue it. What was written in the message stays.

The agent stores the threads, so they are still there after Helix was closed. With Claude, this includes those from Claude Code in a terminal. The titles come from the agent too. What was said in a thread isn't searched.

The agent and the thread that were last open in a directory are opened again the first time that the pane is opened there after Helix was started. Each agent goes on with its own last thread. If Helix doesn't know one, such as for threads from Claude Code in a terminal, it takes the latest one that the agent has for the directory. `Space-i` `n` starts a new one. If another Helix has the thread open, or it's gone, this starts a new one too. Set `restore = false` in the [`[editor.agent]`](./editor.md#editoragent-section) section to always start with a new one.

The threads of the current directory come first, and then those of all other projects. `%project` searches by project, such as `%project helix`. Opening a thread from another project changes the working directory to it, and only works if that workspace is [trusted](./workspace-trust.md).

A thread keeps its own mode, and `options` from the configuration aren't applied to it. The statusline shows which mode that is.

### Switching agents

`Space-i` `s` lists the agents, with the one that was used before at the top. So `Space-i` `s` `Enter` goes back and forth. `/agent opencode` in the message does the same.

Each agent keeps its own conversation, settings and [threads](#threads) while another one is used, until Helix is closed or `:q!` ends them. They don't see each other's conversations. The message that is being written stays. An agent that is working has to finish or be stopped first.

Helix knows `claude` and `opencode`. For opencode, install it with `npm install -g opencode-ai` or as [its website](https://opencode.ai/docs) says, and log in with `opencode auth login`. What opencode asks permission for is set in its own configuration.

`command` in the [`[editor.agent]`](./editor.md#editoragent-section) section is the agent to start with. Other agents and options for each of them can be added there:

```toml
[editor.agent]
command = ["claude-agent-acp"]

[editor.agent.agents.opencode]
options = { mode = "plan" }

[editor.agent.agents.another]
command = ["another-agent", "--acp"]
```

### Keys

| Key                | Description                                                         | Command             |
| -----              | -----------                                                         | -------             |
| `Space-i` `i`      | Open the pane and write a message, or hide it                       | `toggle_agent`      |
| `Space-i` `a`      | Mention the selected lines or the file in the message               | `agent_mention`     |
| `Space-i` `p`      | Answer whether the agent may use a tool                             | `agent_permission`  |
| `Space-i` `o`      | Change the mode, the model and other options                        | `agent_options`     |
| `Space-i` `c`, `Ctrl-c` in the pane | Stop what the agent does                           | `agent_stop`        |
| `Space-i` `n`      | Start a new conversation                                            | `agent_new_session` |
| `Shift-Tab` in the message | Go to the next mode                                         |                     |
| `Space-i` `t`      | Search earlier threads and continue one                             | `agent_threads`     |
| `Space-i` `s`      | Switch to another agent, or back                                    | `agent_switch`      |
| `Ctrl-w` `i`       | Write a message, opening the pane if needed                         | `focus_agent`       |

`:q`, `Ctrl-w` `q` and `Space-i` `i` hide the pane. `:q!` ends the agent and the conversation, as does quitting Helix.
