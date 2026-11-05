define_method(:dm_a) { |x = 1| x }
def dm_c
  define_method(:dm_d) { 1 }
end
define_method(:dm_e) { 2 }
