import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';

@Component({
  selector: 'app-shortcuts',
  imports: [RouterLink],
  templateUrl: './shortcuts.html',
  styleUrl: './shortcuts.css',
})
export class Shortcuts {
  protected readonly shortcuts = [
    { keys: ['Ctrl', 'Enter'], action: 'Run the statement under the caret' },
    { keys: ['Alt', 'X'], action: 'Run the whole script' },
    { keys: ['Ctrl', 'Space'], action: 'Complete tables and columns' },
    { keys: ['Ctrl', 'Shift', 'F'], action: 'Format the SQL' },
    { keys: ['Ctrl', 'Shift', 'E'], action: 'Explain the query plan' },
    { keys: ['Ctrl', ']'], action: 'Open a new SQL script' },
  ];
}
