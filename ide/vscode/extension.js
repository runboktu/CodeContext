const vscode = require("vscode");
const cp = require("child_process");

function workspaceRoot() {
  const folders = vscode.workspace.workspaceFolders;
  return folders && folders.length ? folders[0].uri.fsPath : process.cwd();
}

function aceBinary() {
  return vscode.workspace.getConfiguration("ace").get("binaryPath") || "ace";
}

function runAce(args, title) {
  const output = vscode.window.createOutputChannel(title);
  output.show(true);
  const child = cp.spawn(aceBinary(), ["--repo", workspaceRoot(), ...args], {
    cwd: workspaceRoot()
  });
  child.stdout.on("data", data => output.append(data.toString()));
  child.stderr.on("data", data => output.append(data.toString()));
  child.on("close", code => output.append(`\n[ace exited with ${code}]\n`));
}

function activate(context) {
  context.subscriptions.push(vscode.commands.registerCommand("ace.index", () => {
    runAce(["index"], "ACE Index");
  }));
  context.subscriptions.push(vscode.commands.registerCommand("ace.context", async () => {
    const task = await vscode.window.showInputBox({ prompt: "Task for ACE context bundle" });
    if (task) runAce(["context", task, "--budget", "12000"], "ACE Context");
  }));
  context.subscriptions.push(vscode.commands.registerCommand("ace.testSummary", async () => {
    const command = await vscode.window.showInputBox({ prompt: "Test command", value: "cargo test" });
    if (command) runAce(["test-summary", "--", ...command.split(/\s+/)], "ACE Test Summary");
  }));
}

function deactivate() {}

module.exports = { activate, deactivate };

