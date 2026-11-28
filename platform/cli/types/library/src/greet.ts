/**
 * Builds a greeting.
 * @param who the one greeted
 * @return the greeting
 */
export function greet(who: string): string {
  return `hello ${who} from {{name}}`;
}
