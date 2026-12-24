import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';
import { REPO } from '../links';

@Component({
  selector: 'app-header',
  imports: [RouterLink],
  templateUrl: './header.html',
  styleUrl: './header.css',
})
export class Header {
  protected readonly repo = REPO;
}
