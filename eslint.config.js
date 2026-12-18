import globals from 'globals'
import eslint from '@eslint/js'
import ts from 'typescript-eslint'
import vue from 'eslint-plugin-vue'
import prettier from 'eslint-config-prettier'

export default [
  { ignores: ['artifacts/**', 'node_modules/**', 'target/**', 'dist/**', 'src-tauri/gen/**'] },
  eslint.configs.recommended,
  { files: ['ui/**/*.{vue,ts}'], languageOptions: { globals: globals.browser } },
  ...ts.configs.recommended,
  ...vue.configs['flat/recommended'],
  { files: ['**/*.vue'], languageOptions: { parserOptions: { parser: ts.parser } } },
  { rules: { 'vue/multi-word-component-names': 'off' } },
  prettier,
]
