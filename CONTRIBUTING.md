# Contributing

Thank you for helping. PRISM changes switches that people depend on, so a few things matter more here than elsewhere.

1. **Start with an issue** for anything larger than a fix, so that nobody works for nothing.
2. **Set up** as described in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). You do not need any network equipment.
3. **Keep the rules** in [docs/ENGINEERING_STANDARDS.md](docs/ENGINEERING_STANDARDS.md). The most important one:
   nothing changes a switch except through the [one procedure](docs/CHANGES.md).
4. **Add a test that fails without your change.** For anything that talks to a switch, also test what happens when
   the switch refuses, lies or goes away.
5. **Run the checks** listed in the development guide before you open a pull request.
6. **Say what you did not test.** A sentence is enough.

Never put real configurations, addresses, passwords or names of customers into issues, tests or commits. The
simulated network has plenty of invented ones.

Security problems do not belong in public issues. See [SECURITY.md](SECURITY.md).

Contributions are licensed under the [MIT license](LICENSE), like the rest.
