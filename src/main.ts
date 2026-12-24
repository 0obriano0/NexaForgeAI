import { createApp } from 'vue'
import { createPinia } from 'pinia'
import { createRouter, createWebHashHistory } from 'vue-router'
import App from './App.vue'
import InferencePage from './pages/InferencePage.vue'
import Launchpad from './pages/Launchpad.vue'
import Dashboard from './pages/Dashboard.vue'
import SettingsPage from './pages/SettingsPage.vue'
import ComingSoon from './pages/ComingSoon.vue'
import { navigation } from './navigation'
import './style.css'
import './inference.css'

const routes = navigation.map(({ path, title }) => ({
  path, name: title,
  component: path === '/' || path === '/create' ? Launchpad :
    path === '/models' || path === '/engines' ? InferencePage :
    path === '/hardware' ? Dashboard :
    path === '/settings' || path === '/storage' ? SettingsPage : ComingSoon,
}))
const router = createRouter({
  history: createWebHashHistory(),
  routes: [...routes, { path: '/:any(.*)', redirect: '/' }],
})
createApp(App).use(createPinia()).use(router).mount('#app')
