// The commit message rules: type(scope): what changed.
export default {
  extends: ["@commitlint/config-conventional"],
  rules: {
    "subject-case": [0],
    "header-max-length": [2, "always", 110],
  },
};
