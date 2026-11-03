begin
  raise ArgumentError, "first"
rescue => e1
  begin
    raise e1, "second"
  rescue => e2
    puts e2.message
    c = e2.cause
    puts c.message if c
    puts e1.cause.nil?
  end
end
