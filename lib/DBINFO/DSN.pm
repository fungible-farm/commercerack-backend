package DBINFO::DSN;

## pure DSN builders (no DBI/CFG deps) so they are unit-testable: prove -l t/dbinfo_dsn.t
## 🤓 container config is 12-factor env (DB_*); legacy per-tenant platform.yaml creds only apply to dbtype=mysql.
use strict;
use warnings;

## dbtype resolution: env DB_TYPE > commercerack.ini [db] type > 'mysql' (legacy default)
## ex: dbtype(undef) # output: mysql
sub dbtype {
	my ($cfgval) = @_;
	return $ENV{'DB_TYPE'} || $cfgval || 'mysql';
	}

## returns ($dsn,$user,$pass) for DBD::Pg; args (name host port user pass) beat DB_* env.
## ex: pg(host=>'postgres') # output: ('DBI:Pg:dbname=commercerack;host=postgres;port=5432','commercerack','')
sub pg {
	my (%o) = @_;
	my $name = $o{'name'} // $ENV{'DB_NAME'} // 'commercerack';
	my $host = $o{'host'} // $ENV{'DB_HOST'} // 'localhost';
	my $port = $o{'port'} // $ENV{'DB_PORT'} // 5432;
	my $user = $o{'user'} // $ENV{'DB_USER'} // 'commercerack';
	my $pass = $o{'pass'} // $ENV{'DB_PASS'} // '';
	return ("DBI:Pg:dbname=$name;host=$host;port=$port", $user, $pass);
	}

1;
