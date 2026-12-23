import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './brand/devora-tokens.css'
import './brand/devora-componentes.css'
import './index.css'
import App from './App.tsx'

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
