import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

// https://vite.dev/config/
export default defineConfig({
  plugins: [react()],
  build: {
    rolldownOptions: {
      output: {
        codeSplitting: {
          includeDependenciesRecursively: false,
          groups: [
            {
              name: 'react-vendor',
              test: /node_modules[\\/](react|react-dom|scheduler)[\\/]/,
            },
            {
              name: 'xterm-core',
              test: /node_modules[\\/]@xterm[\\/](xterm|addon-fit|addon-search|addon-unicode11|addon-web-links)[\\/]/,
            },
            {
              name: 'codemirror-core',
              test: /node_modules[\\/](@codemirror[\\/](state|view|language|commands|search)|@lezer[\\/](common|highlight|lr)|style-mod|w3c-keyname|crelt)[\\/]/,
            },
          ],
        },
      },
    },
  },
})
