#!/usr/bin/env python3
"""Packs lists of address ranges into the table that tells Doorman where an address is.

    Scripts/countries.py ipv4.csv ipv6.csv countries

Each line of a list has the first and the last address of a range, and the two letters of its country. The table
starts with the number of its IPv4 entries. An entry is the first address of a range, or the first half of an
IPv6 address, and the two letters. Zeros stand for no country.
"""

import csv
import struct
import sys
from ipaddress import ip_address

NOWHERE = b"\0\0"


def entries(file, unit):
    """Yields where each country begins. The unit is how many addresses an entry can tell apart."""
    here, country = 0, NOWHERE
    for first, last, code in csv.reader(open(file, encoding="ascii")):
        start, end = int(ip_address(first)) // unit, int(ip_address(last)) // unit + 1
        if start > here and country != NOWHERE:
            yield here, NOWHERE
            country = NOWHERE
        if code.encode() != country:
            country = code.encode()
            yield start, country
        here = end
    yield here, NOWHERE


def main(ipv4_file, ipv6_file, table):
    ipv4 = [struct.pack(">I2s", *entry) for entry in entries(ipv4_file, 1) if entry[0] < 2**32]
    ipv6 = [struct.pack(">Q2s", *entry) for entry in entries(ipv6_file, 2**64)]
    with open(table, "wb") as file:
        file.write(struct.pack(">I", len(ipv4)) + b"".join(ipv4) + b"".join(ipv6))


main(*sys.argv[1:])
