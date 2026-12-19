import * as vscode from 'vscode';
import { LanguageClient } from 'vscode-languageclient/node';
import { Location, Position } from 'vscode-languageserver-protocol';

// The server can only send plain data, the editor's own command needs its own types
export function init(client: LanguageClient, context: vscode.ExtensionContext) {
  context.subscriptions.push(vscode.commands.registerCommand('hemtt.showReferences', async (uri: string, position: Position, locations: Location[]) => {
    const convert = client.protocol2CodeConverter;
    await vscode.commands.executeCommand(
      'editor.action.showReferences',
      convert.asUri(uri),
      convert.asPosition(position),
      locations.map((location) => convert.asLocation(location)),
    );
  }));
}
