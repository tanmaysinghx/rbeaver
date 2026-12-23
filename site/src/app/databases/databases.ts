import { Component } from '@angular/core';

@Component({
  selector: 'app-databases',
  templateUrl: './databases.html',
  styleUrl: './databases.css',
})
export class Databases {
  protected readonly databases = [
    { name: 'SQLite', icon: 'sqlite', status: 'Tested end to end', stage: 'ok' },
    { name: 'MySQL', icon: 'mysql', status: 'Works, tried on a live server', stage: '' },
    { name: 'PostgreSQL', icon: 'postgresql', status: 'Works, tried on a live server', stage: '' },
    { name: 'MariaDB', icon: 'mariadb', status: 'Works, tried on a live server', stage: '' },
    { name: 'Oracle', icon: '', status: 'Experimental, not yet run on a server', stage: '' },
    { name: 'DuckDB', icon: 'duckdb', status: 'Planned', stage: 'soon' },
    { name: 'SQL Server', icon: 'sqlserver', status: 'Planned', stage: 'soon' },
    { name: 'ClickHouse', icon: 'clickhouse', status: 'Planned', stage: 'soon' },
  ];
}
