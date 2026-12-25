import { createApp } from 'vue'
import { createPinia } from 'pinia'
import { createRouter, createWebHashHistory } from 'vue-router'
import ChatPage from './pages/ChatPage.vue'
import AgentPage from './pages/AgentPage.vue'
import KnowledgePage from './pages/KnowledgePage.vue'
import SearchPage from './pages/SearchPage.vue'
import App from './App.vue'
import InferencePage from './pages/InferencePage.vue'
import Launchpad from './pages/Launchpad.vue'
import Dashboard from './pages/Dashboard.vue'
import SettingsPage from './pages/SettingsPage.vue'
import StorePage from './pages/StorePage.vue'
import ComingSoon from './pages/ComingSoon.vue'
import { navigation } from './navigation'
import './style.css'
import './inference.css'

const routes = navigation.map(({ path, title }) => ({
  path, name: title,
  component: path === '/chat' ? ChatPage : path === '/agent' ? AgentPage : path === '/search' ? SearchPage : path === '/' || path === '/create' ? Launchpad :
    path === '/models' || path === '/engines' ? InferencePage :
    path === '/store' ? StorePage : path === '/knowledge' ? KnowledgePage :
    path === '/hardware' ? Dashboard :
    path === '/settings' || path === '/storage' ? SettingsPage : ComingSoon,
}))
const router = createRouter({
  history: createWebHashHistory(),
  routes: [...routes, { path: '/:any(.*)', redirect: '/' }],
})
createApp(App).use(createPinia()).use(router).mount('#app')
