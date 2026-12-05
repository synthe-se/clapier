import { mount } from 'svelte';
import '@fontsource-variable/fraunces';
import './styles/app.css';
import App from './App.svelte';
import { keepShell } from '#lib/offline.ts';

mount(App, { target: document.getElementById('app')! });
void keepShell();
