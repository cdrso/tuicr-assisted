import sys

from bank import Bank


def main(argv):
    bank = Bank()
    bank.open("alice", 100)
    bank.open("bob", 50)
    cmd, *args = argv
    if cmd == "balance":
        print(bank.balance(args[0]))
    else:
        print(f"unknown command: {cmd}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
