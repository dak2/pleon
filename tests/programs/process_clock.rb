t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
t1 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
puts t1 >= t0
$stderr.puts "to stderr"
$stdout.puts "to stdout"
$stdout.print "a"
$stdout.print "b\n"
puts 1.25.round(1)
puts 2.675.round(2)
puts (-1.25).round(1)
puts 3.14159.round(3)
puts 1.0e20.round(2)
puts 0.000123456.round(5)
a = [3, 1, 2].sort_by { |x| x }
puts a.first
puts a.last
puts ["bb", "a", "ccc"].sort_by { |s| s }.last
puts [1.5, -2.0, 0.5].sort_by { |f| f }.first
puts [3, 1, 2].sort_by { |x| -x }.first
puts [4, 2, 4, 1].sort_by { |x| x % 2 }.length
