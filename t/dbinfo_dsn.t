#!/usr/bin/env perl
# unit: DBINFO::DSN::pg builds a DBD::Pg DSN from args, falling back to DB_* env.
use strict; use warnings;
use FindBin; use lib "$FindBin::Bin/../lib";
use Test::More;
use DBINFO::DSN;

{
	local %ENV = (%ENV);
	delete @ENV{qw(DB_HOST DB_PORT DB_NAME DB_USER DB_PASS)};
	my ($dsn,$u,$p) = DBINFO::DSN::pg();
	is($dsn, 'DBI:Pg:dbname=commercerack;host=localhost;port=5432', 'defaults');	# output: DBI:Pg:dbname=commercerack;host=localhost;port=5432
	is($u, 'commercerack', 'default user');
	is($p, '', 'default pass empty');
}
{
	local %ENV = (%ENV, DB_HOST=>'postgres', DB_PORT=>'6543', DB_NAME=>'shop', DB_USER=>'u', DB_PASS=>'s3cret');
	my ($dsn,$u,$p) = DBINFO::DSN::pg();
	is($dsn, 'DBI:Pg:dbname=shop;host=postgres;port=6543', 'env');
	is_deeply([$u,$p], ['u','s3cret'], 'env creds');
	($dsn) = DBINFO::DSN::pg(host=>'h', name=>'n');
	is($dsn, 'DBI:Pg:dbname=n;host=h;port=6543', 'args beat env');
}
{
	local %ENV = (%ENV, DB_HOST=>'/var/run/postgresql');
	my ($dsn) = DBINFO::DSN::pg(port=>5432, name=>'x');
	is($dsn, 'DBI:Pg:dbname=x;host=/var/run/postgresql;port=5432', 'unix socket dir passes through as host');
}
{
	local %ENV = (%ENV);
	delete $ENV{DB_TYPE};
	is(DBINFO::DSN::dbtype(undef), 'mysql', 'legacy default mysql');
	is(DBINFO::DSN::dbtype('pg'), 'pg', 'cfg value');
	$ENV{DB_TYPE} = 'pg';
	is(DBINFO::DSN::dbtype('mysql'), 'pg', 'env DB_TYPE beats cfg');
}
done_testing;
