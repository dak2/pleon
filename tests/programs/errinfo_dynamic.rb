def ed_show(tag)
  e = $!
  if e.nil?
    puts "#{tag}: nil"
  else
    puts "#{tag}: #{e.message}"
  end
end

ed_show("top")
begin
  raise "outer"
rescue
  ed_show("clause")
  [1].each { |_| ed_show("block") }
  begin
    raise KeyError, "inner"
  rescue
    ed_show("nested")
  end
  ed_show("after nested")
end
ed_show("after")

def ed_inner
  raise "x"
rescue
  raise ArgumentError, "y"
end

begin
  ed_inner
rescue ArgumentError => e
  puts e.message
  c = e.cause
  puts c.nil? ? "no cause" : "cause: #{c.message}"
end
ed_show("after method")

begin
  raise
rescue => e
  puts e.message
end

x = (raise "modifier" rescue $!)
puts x.message
ed_show("end")
