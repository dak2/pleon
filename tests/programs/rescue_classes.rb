class RsError < StandardError
end

class RsDbError < RsError
end

def rs_connect(n)
  raise RsDbError, "no route #{n}" if n > 2
  raise ArgumentError, "too small" if n < 0
  n
end

def rs_try(n)
  rs_connect(n)
rescue RsError => e
  puts "app error: #{e.message}"
  -1
rescue ArgumentError
  puts "argument"
  -2
ensure
  puts "tried #{n}"
end

puts rs_try(1)
puts rs_try(3)
puts rs_try(-5)

begin
  begin
    rs_connect(7)
  rescue ArgumentError
    puts "inner wrong"
  end
rescue RsDbError => db
  puts "outer got #{db.message}"
end

begin
  begin
    rs_connect(9)
  rescue RsError => e
    puts "reraise"
    raise e
  end
rescue StandardError => any
  puts "again #{any.message}"
end

err = RsError.new("made")
begin
  raise err
rescue RsError => made
  puts made.message
end
