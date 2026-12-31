const path = require("path");
const Dotenv = require("dotenv-webpack");

const HtmlWebpackPlugin = require("html-webpack-plugin");
const CopyWebpackPlugin = require("copy-webpack-plugin");
const TerserPlugin = require("terser-webpack-plugin");
const MiniCssExtractPlugin = require("mini-css-extract-plugin");
const CssMinimizerPlugin = require("css-minimizer-webpack-plugin");

const vanillaCookieConsentDist = path.dirname(
  require.resolve("vanilla-cookieconsent/dist/cookieconsent.css"),
);

module.exports = (_env, argv) => {
  const devMode = argv.mode !== "production";
  console.log("Webpack build mode:", argv.mode);
  console.log("  devMode:", devMode);

  return {
    output: {
      filename: "bundle.[contenthash].js",
      publicPath: "/",
    },
    module: {
      rules: [
        {
          test: /\.(js|jsx|ts|tsx)$/,
          exclude: /node_modules/,
          loader: "babel-loader",
          options: {
            presets: [
              "@babel/preset-env",
              [
                "@babel/preset-react",
                {
                  runtime: "automatic",
                  development: devMode,
                },
              ],
              "@babel/preset-typescript",
            ],
          },
        },
        {
          test: /.s?css$/,
          include: [
            path.resolve(__dirname, "src"),
            vanillaCookieConsentDist,
          ],
          use: [
            argv.mode === "production"
              ? MiniCssExtractPlugin.loader
              : "style-loader",
            {
              loader: "css-loader",
              options: { importLoaders: 1 },
            },
            "postcss-loader",
          ],
        },
        {
          test: /\.(svg|jpg|webp|png)$/,
          type: "asset/resource",
        },
      ],
    },
    resolve: {
      extensions: ["*", ".ts", ".tsx", ".js", ".jsx"],
      alias: {
        "@": path.resolve(__dirname, "src"),
        "@app": path.resolve(__dirname, "src/app"),
        "@components": path.resolve(__dirname, "src/components"),
        "@demo": path.resolve(__dirname, "demo"),
        "@hooks": path.resolve(__dirname, "src/hooks"),
        "@images": path.resolve(__dirname, "images"),
        "@routes": path.resolve(__dirname, "src/routes"),
        "@utils": path.resolve(__dirname, "src/utils"),
        "@workers": path.resolve(__dirname, "src/workers"),
      },
    },
    plugins: [
      new Dotenv({
        path: `./.env.${
          argv.mode === "production" ? "production" : "development"
        }`,
        systemvars: true,
      }),
      new HtmlWebpackPlugin({
        title: "DcaPal - A smart assistant for your periodic investments",
        template: path.resolve(__dirname, "src", "index.html"),
        // The plugin's own minifier stays off because its package
        // (html-minifier-terser) is not installed; webpack's built-in HTML
        // minimizer (optimization.minimize below) minifies the emitted HTML.
        minify: false,
      }),
      new CopyWebpackPlugin({
        patterns: [
          {
            from: path.resolve(__dirname, "static"),
            to: path.resolve(__dirname, "dist"),
          },
        ],
      }),
      new MiniCssExtractPlugin({
        filename: "[name].[contenthash].css",
        chunkFilename: "[id].[contenthash].css",
      }),
    ],
    optimization: {
      // Production builds minify the emitted HTML with webpack's built-in
      // minimizer. JavaScript and CSS stay with the plugins listed below, so
      // the built-in minimizer is limited to HTML.
      minimize: devMode
        ? false
        : {
            javascript: false,
            css: false,
            html: { collapseWhitespace: "smart" },
          },
      minimizer: [
        new TerserPlugin(),
        new CssMinimizerPlugin({
          minimizerOptions: {
            preset: "default",
          },
        }),
        // Keep webpack's built-in minimizers (HTML) alongside the plugins.
        "...",
      ],
    },
    experiments: {
      asyncWebAssembly: true,
      syncWebAssembly: true,
    },
  };
};
