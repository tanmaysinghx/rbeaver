import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';

@Component({
  selector: 'app-features',
  imports: [RouterLink],
  templateUrl: './features.html',
  styleUrl: './features.css',
})
export class Features {
  protected readonly join = `-- sales.csv, PostgreSQL and MySQL
SELECT c.name, sum(s.amount) AS sold, sum(p.amount) AS paid
FROM   sales AS s
JOIN   "Shop"."public"."customers" AS c ON c.id = s.customer_id
JOIN   "Billing"."payments" AS p ON p.sale_id = s.id
GROUP  BY c.name;`;
  protected readonly more = [
    { title: 'Fetch as you scroll.', text: 'Results arrive in pages, or all at once when you ask.' },
    { title: 'Take the data with you.', text: 'Export to CSV, TSV, JSON, Markdown, SQL or Excel.' },
    { title: 'Commit when you’re ready.', text: 'Switch each connection between auto-commit and manual transactions.' },
    { title: 'Passwords stay in your keychain.', text: 'They are never written to a config file.' },
    { title: 'Read and edit routines.', text: 'Open the source of procedures, functions and triggers, then save it back.' },
    { title: 'Compare and catch up.', text: 'Compare two schemas or tables and get the script that makes them equal.' },
    { title: 'Ask for a query.', text: 'An optional AI assistant writes, explains and fixes SQL. It never runs anything.' },
    { title: 'Use it from a terminal.', text: 'rbeaver-cli runs queries and exports results with your saved connections.' },
    { title: 'Reach servers behind SSH.', text: 'Tunnels work with keys, agents, jump servers and one-time codes.' },
    { title: 'Keep your scripts in Git.', text: 'Commit them, see what changed and open an older version.' },
    { title: 'Fill a table with test data.', text: 'Made-up rows suit the column names and respect foreign keys.' },
    { title: 'The window keeps responding.', text: 'Every connection works on its own background thread.' },
  ];
}
