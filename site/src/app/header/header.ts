import { Component } from '@angular/core';
import { REPO } from '../links';

@Component({
  selector: 'app-header',
  templateUrl: './header.html',
  styleUrl: './header.css',
})
export class Header {
  protected readonly repo = REPO;
}
