import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';

@Component({
  selector: 'app-databases',
  imports: [RouterLink],
  templateUrl: './databases.html',
  styleUrl: './databases.css',
})
export class Databases {
  protected readonly databases = [
    { name: 'SQLite', icon: 'sqlite', status: 'Tested end to end', stage: 'ok' },
    { name: 'DuckDB', icon: 'duckdb', status: 'Built in and tested', stage: 'ok' },
    { name: 'MySQL', icon: 'mysql', status: 'Works, tried on a live server', stage: '' },
    { name: 'PostgreSQL', icon: 'postgresql', status: 'Works, tried on a live server', stage: '' },
    { name: 'MariaDB', icon: 'mariadb', status: 'Works, tried on a live server', stage: '' },
    { name: 'ClickHouse', icon: 'clickhouse', status: 'Reading tried on a live server, writing not yet', stage: '' },
    { name: 'SQL Server', icon: 'sqlserver', status: 'Experimental, not yet run on a real server', stage: '' },
    { name: 'Oracle', icon: '', status: 'Experimental, not yet run on a server', stage: '' },
  ];
}
