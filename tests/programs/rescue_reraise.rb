begin
  begin
    raise ArgumentError, "inner"
  rescue ArgumentError
    puts "saw it"
    raise
  end
rescue => e
  puts "outer #{e.message}"
end

begin
  raise "current"
rescue
  puts $!.message
end

begin
  begin
    1 / 0
  rescue ZeroDivisionError => z
    raise
  end
rescue ZeroDivisionError => e
  puts "kept #{e.message}"
end

begin
  raise "outer one"
rescue
  begin
    raise "inner one"
  rescue
    puts $!.message
  end
  puts $!.message
end

begin
  begin
    raise "with ensure"
  rescue
    raise
  ensure
    puts "ensured"
  end
rescue => e
  puts e.message
end

def rx_log(n)
  puts 10 / n
rescue ZeroDivisionError
  puts "logging"
  raise
end

begin
  rx_log(0)
rescue => e
  puts "caller #{e.message}"
end
